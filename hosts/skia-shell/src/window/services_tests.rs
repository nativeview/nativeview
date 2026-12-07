//! Deep unit & integration tests for `SkiaHostServices`, Direct-FFI `AppScene` (`0x001A`),
//! modal close-blocking, cascading child cleanup, live typed OS theme / locale updates over
//! `TypedEventBus`, and app-driven `CloseRequested` veto/allow flows.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    ColorRgba, FrameId, LocalAsyncTable, NvHostStatus, SurfaceId, SurfaceToken,
    METHOD_WINDOW_REQUEST_FRAME, SERVICE_WINDOW,
};
use nativeview_tables::tables::register_core_tables;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_clipboard::spec::ClipboardBackend as DirectClipboardOps;
use nativeview_clipboard::{ClipboardService, DirectClipboardClient, MemoryClipboard};
use nativeview_desktop_menu::{
    DesktopMenuBackend, DesktopMenuCapabilities, DesktopMenuService, DirectDesktopMenuClient,
    MemoryDesktopMenu, MenuBuilder, MenuItemPatch,
};
use nativeview_engine::{Viewport, WakeBridge};
use nativeview_filesystem::{
    DirectFilesystemClient, FilesystemBackend, FilesystemService, MemoryFilesystem,
    StandardPathKind,
};
use nativeview_haptics::{
    DirectHapticsClient, HapticsBackend, HapticsService, ImpactStyle, MemoryHaptics,
    NotificationHaptic,
};
use nativeview_notifications::{
    DirectNotificationsClient, MemoryNotifications, NotificationEventKind, NotificationPermission,
    NotificationRequest, NotificationUrgency, NotificationsBackend, NotificationsService,
};
use nativeview_host_services::{
    FfiHostServices, HostServiceProvider, MemoryHostServices, ServiceError, ServiceSlots,
};
use nativeview_interop::{
    NvChannelBus, SurfacePresentation, WindowCommand, WindowDescriptor, WindowError,
    WindowLifecycleEvent, WindowLifecycleState, WindowRect,
};
use nativeview_linking::spec::LinkingBackend as DirectLinkingOps;
use nativeview_linking::{DirectLinkingClient, LinkingService, MemoryLinking};
use nv_runtime::direct::{next_global_reload_gen, DirectSurfaceBinding};
use nativeview_secure_store::{
    DirectSecureStoreClient, MemorySecureStore, SecureStoreBackend, SecureStoreService,
};
use nativeview_system_env::spec::SystemEnvBackend as DirectSystemEnvOps;
use nativeview_system_env::{
    ColorScheme, ContrastLevel, DirectSystemEnvClient, LocaleSnapshot, MemorySystemEnv,
    SystemEnvBridge, SystemEnvService, TextDirection, ThemeSnapshot,
};
use winit::window::Theme as WinitTheme;

use super::multi_window::HeadlessMultiWindowHost;
use super::{
    CoreHostServices, DesktopApp, DesktopHostBridge, DesktopHostError, DesktopHostEvent,
    DesktopSession,
};
use crate::services::{winit_theme_to_color_scheme, SkiaHostServices};

/// Serializes unit tests that register custom in-memory backends into `DirectHostRegistry::global()`.
pub(super) static DIRECT_REGISTRY_TEST_LOCK: Mutex<()> = Mutex::new(());

pub(super) struct TestMemoryHandles {
    pub(super) linking: Arc<MemoryLinking>,
    pub(super) haptics: Arc<MemoryHaptics>,
    pub(super) notifications: Arc<MemoryNotifications>,
    pub(super) desktop_menu: Arc<MemoryDesktopMenu>,
    pub(super) channel_bus: Arc<Mutex<NvChannelBus>>,
}

pub(super) fn make_memory_services() -> (TestMemoryHandles, Arc<SkiaHostServices>) {
    let mem = Arc::new(MemoryHostServices::new());
    let fs = Arc::new(MemoryFilesystem::new());
    fs.set_standard_path(StandardPathKind::Cache, "/tmp/nv-test-cache");
    let linking = Arc::new(MemoryLinking::new());
    let haptics = Arc::new(MemoryHaptics::new());
    let notifications = Arc::new(MemoryNotifications::with_permission(
        NotificationPermission::Granted,
    ));
    let desktop_menu = Arc::new(MemoryDesktopMenu::new());
    let sys_env = Arc::new(MemorySystemEnv::with_initial(
        ThemeSnapshot {
            color_scheme: Some(ColorScheme::Light),
            contrast: ContrastLevel::Standard,
            reduced_motion: false,
            reduced_transparency: false,
            accent_rgba: 0x3B82_F6FF,
            font_scale_x1000: 1000,
            scale_factor_x100: 100,
        },
        LocaleSnapshot {
            tag: "en-US".into(),
            language: "en".into(),
            region: "US".into(),
            text_direction: TextDirection::Ltr,
            uses_24h_clock: false,
            timezone: "UTC".into(),
        },
    ));
    let slots = ServiceSlots::builder()
        .set_value(ClipboardService::new(Arc::new(MemoryClipboard::new())))
        .set::<FilesystemService>(Arc::new(FilesystemService::new(fs)))
        .set::<SecureStoreService>(Arc::new(SecureStoreService::new(Arc::new(MemorySecureStore::new()))))
        .set_value(LinkingService::new(Arc::clone(&linking)))
        .set_value(SystemEnvService::new(sys_env))
        .set::<HapticsService>(Arc::new(HapticsService::new(Arc::clone(&haptics))))
        .set::<NotificationsService>(Arc::new(NotificationsService::new(Arc::clone(&notifications))))
        .set::<DesktopMenuService>(Arc::new(DesktopMenuService::new(Arc::clone(&desktop_menu))))
        .build();

    let channel_bus = mem.channel_bus();
    let svc = SkiaHostServices::with_slots_and_provider(slots, mem);
    (
        TestMemoryHandles {
            linking,
            haptics,
            notifications,
            desktop_menu,
            channel_bus,
        },
        svc,
    )
}

#[test]
fn skia_host_services_dispatches_all_sdk_capabilities_direct_ffi_and_channel_bus() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (handles, services) = make_memory_services();
    let (direct_binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let env = direct_binding.env();
    let local_async = Arc::new(LocalAsyncTable::new());

    // SAFETY: `direct_binding` stays alive and registered for the entire scope of this test.
    let (
        clipboard,
        filesystem,
        secure_store,
        linking,
        system_env,
        haptics,
        notifications,
        desktop_menu,
    ) = unsafe {
        (
            DirectClipboardClient::from_env(env, Arc::clone(&local_async))
                .expect("direct clipboard ops"),
            DirectFilesystemClient::from_env(env, Arc::clone(&local_async))
                .expect("direct filesystem ops"),
            DirectSecureStoreClient::from_env(env, Arc::clone(&local_async))
                .expect("direct secure-store ops"),
            DirectLinkingClient::from_env(env, Arc::clone(&local_async))
                .expect("direct linking ops"),
            DirectSystemEnvClient::from_env(env, Arc::clone(&local_async))
                .expect("direct system-env ops"),
            DirectHapticsClient::from_env(env, Arc::clone(&local_async))
                .expect("direct haptics ops"),
            DirectNotificationsClient::from_env(env, Arc::clone(&local_async))
                .expect("direct notifications ops"),
            DirectDesktopMenuClient::from_env(env, Arc::clone(&local_async))
                .expect("direct desktop-menu ops"),
        )
    };

    // 1. Clipboard round-trip (> 16 KiB single-pass Direct-FFI transfer, zero 4 KiB retry).
    assert!(!clipboard.has_text().unwrap());
    let large_text = "NV-DIRECT-CLIPBOARD-".repeat(1200);
    clipboard.write_text(&large_text).unwrap();
    assert!(clipboard.has_text().unwrap());
    assert_eq!(
        clipboard.read_text().unwrap().as_deref(),
        Some(large_text.as_str())
    );
    clipboard.clear().unwrap();
    assert!(!clipboard.has_text().unwrap());

    // 2. Filesystem standard path
    assert_eq!(
        filesystem.standard_path(StandardPathKind::Cache).unwrap(),
        "/tmp/nv-test-cache"
    );

    // 3. Secure store set/get/delete
    secure_store
        .set("nv.studio", "token", b"top-secret-bytes")
        .unwrap();
    assert_eq!(
        secure_store
            .get("nv.studio", "token")
            .unwrap()
            .as_deref(),
        Some(b"top-secret-bytes".as_slice())
    );
    assert!(secure_store.delete("nv.studio", "token").unwrap());
    assert_eq!(secure_store.get("nv.studio", "token").unwrap(), None);

    // 4. Linking
    assert!(linking.can_open_url("https://nv.dev").unwrap());
    linking.open_url("https://nv.dev/docs").unwrap();
    assert_eq!(
        handles.linking.opened_urls(),
        vec!["https://nv.dev/docs".to_owned()]
    );

    // 5. SystemEnv (direct #[repr(C)] ThemeSnapshot + LocaleSnapshot across Direct C ABI)
    let theme = ThemeSnapshot::from(system_env.get_theme().unwrap());
    assert_eq!(theme.color_scheme, Some(ColorScheme::Light));
    assert_eq!(theme.accent_rgba, 0x3B82_F6FF);
    let locale = system_env.get_locale().unwrap();
    assert_eq!(locale.tag, "en-US");
    assert_eq!(locale.text_direction, TextDirection::Ltr);

    // 6. Direct typed Haptics
    haptics.impact(ImpactStyle::Medium).unwrap();
    haptics.notification(NotificationHaptic::Success).unwrap();
    haptics.selection().unwrap();
    assert_eq!(handles.haptics.log().len(), 3);

    // 6a. Direct typed Notifications (`interface_id = 0x0015`)
    assert_eq!(
        notifications.check_permission().unwrap(),
        NotificationPermission::Granted
    );
    notifications
        .schedule_or_show(NotificationRequest {
            id: "skia-test-1".into(),
            title: "Build Complete".into(),
            body: "All checks green".into(),
            subtitle: Some("Skia".into()),
            tag: Some("ci".into()),
            urgency: NotificationUrgency::Normal,
            silent: false,
            action_labels: vec!["Open".into()],
        })
        .unwrap();
    assert_eq!(handles.notifications.active_notifications().len(), 1);
    handles.notifications.simulate_click("skia-test-1", Some(0)).unwrap();
    let polled = notifications.poll_events().unwrap();
    assert_eq!(polled.len(), 1);
    assert_eq!(polled[0].kind, NotificationEventKind::Clicked);
    assert_eq!(polled[0].id, "skia-test-1");
    assert_eq!(polled[0].action_index, Some(0));
    assert!(notifications.poll_events().unwrap().is_empty());
    notifications.cancel_all().unwrap();

    // 6b. Direct typed DesktopMenu (`interface_id = 0x0017`)
    assert_eq!(
        desktop_menu.capabilities().unwrap(),
        DesktopMenuCapabilities {
            has_app_menu_bar: true,
            has_window_menu_bar: true,
            has_native_context_menu: true,
            has_system_tray: true,
            has_tray_title: true,
            has_tray_anchor_rect: true,
            has_tray_split_clicks: true,
            reserved: 0,
        }
    );
    let menu = MenuBuilder::new()
        .submenu(1, "File", |m| m.action(10, "New", "CmdOrCtrl+N"))
        .build_items()
        .unwrap();
    desktop_menu.set_app_menu(menu).unwrap();
    assert_eq!(handles.desktop_menu.app_menu().len(), 2);
    desktop_menu
        .update_item(MenuItemPatch {
            item_id: 10,
            label: Some("New File".into()),
            enabled: Some(false),
            checked: None,
        })
        .unwrap();
    assert_eq!(handles.desktop_menu.app_menu()[1].label, "New File");
    assert!(!handles.desktop_menu.app_menu()[1].enabled);

    // 7. NvChannelBus publish from app through lean NV_IFACE_HOST = 5 callback
    let ffi = FfiHostServices::with_callbacks(services.callbacks());
    let received = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let rx_clone = Arc::clone(&received);
    let custom_channel_id = {
        let mut bus = handles.channel_bus.lock().unwrap();
        let id = bus.ensure_channel("skia.custom").unwrap();
        bus.subscribe_by_id(id, None, false, move |msg| {
            rx_clone.lock().unwrap().push(msg.as_bytes().to_vec());
        })
        .unwrap();
        id
    };
    ffi.channel_publish(custom_channel_id, true, b"binary-channel-frame")
        .unwrap();
    assert_eq!(
        received.lock().unwrap().as_slice(),
        &[b"binary-channel-frame".to_vec()]
    );

    // 8. Async frame wakeup (`METHOD_WINDOW_REQUEST_FRAME = 1`) + unsupported raw C-ABI service error paths
    assert!(!services.take_pending_app_wake());
    let wake_resp = ffi
        .invoke_sync(SERVICE_WINDOW, METHOD_WINDOW_REQUEST_FRAME, &[])
        .expect("METHOD_WINDOW_REQUEST_FRAME must succeed");
    assert!(wake_resp.is_empty());
    assert!(services.take_pending_app_wake());
    assert!(!services.take_pending_app_wake());
    assert!(matches!(
        ffi.invoke_sync(SERVICE_WINDOW, 99, &[]),
        Err(ServiceError::Unsupported)
    ));
    assert!(matches!(
        ffi.invoke_sync(0x9999, 1, &[]),
        Err(ServiceError::Unsupported)
    ));

    // 9. Raw C-ABI null host_ctx safety checks
    let cb = services.callbacks();
    let invoke = cb.invoke.unwrap();
    let publish = cb.channel_publish.unwrap();
    let mut out_len = 0usize;
    // SAFETY: Verifying null `host_ctx` guard with valid `out_len` pointer.
    let status_null_ctx = unsafe {
        invoke(
            std::ptr::null_mut(),
            SERVICE_WINDOW,
            1,
            1,
            nativeview_abi::NvBufferSlice::EMPTY,
            std::ptr::null_mut(),
            0,
            &mut out_len,
        )
    };
    assert_eq!(
        NvHostStatus::from_i32(status_null_ctx),
        NvHostStatus::InvalidArg
    );
    // SAFETY: Verifying null `host_ctx` guard on `channel_publish` with empty slice.
    let status_null_pub =
        unsafe { publish(std::ptr::null_mut(), 1, 0, nativeview_abi::NvBufferSlice::EMPTY) };
    assert_eq!(
        NvHostStatus::from_i32(status_null_pub),
        NvHostStatus::InvalidArg
    );

    drop(direct_binding);
}

#[test]
fn app_scene_queues_typed_commands_before_sink_and_flushes_fifo_into_sink() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (_mem, services) = make_memory_services();
    let scene = services.app_scene();
    scene
        .register_initial_surface(
            SurfaceId::ROOT,
            "main",
            SurfacePresentation::PrimaryWindow(WindowDescriptor::new("Main", 640.0, 480.0)),
            nativeview_app_scene::AppPresence::Standard,
        )
        .unwrap();

    use nativeview_app_scene::AppSceneBackend;
    scene
        .set_surface_title(SurfaceId::ROOT.raw(), "First")
        .unwrap();
    scene.focus_surface(SurfaceId::ROOT.raw()).unwrap();

    let forwarded = Arc::new(Mutex::new(Vec::<nativeview_app_scene::AppSceneCommand>::new()));
    let fwd_clone = Arc::clone(&forwarded);
    scene.set_command_sink(Arc::new(move |cmd| {
        fwd_clone.lock().unwrap().push(cmd);
    }));
    assert_eq!(forwarded.lock().unwrap().len(), 2);

    scene.request_app_quit().unwrap();
    assert_eq!(forwarded.lock().unwrap().len(), 3);
    assert!(scene.drain_queued_commands().is_empty());
}

/// Host-aware app mock backed directly by `SkiaHostServices` to test live `TypedEventBus`
/// theme/locale delivery and `CloseRequested` veto/allow flows.
struct HostAwareMockApp {
    surface_id: SurfaceId,
    services: Option<Arc<CoreHostServices>>,
    frame_buf: Vec<u8>,
    themes_seen: Arc<Mutex<Vec<ThemeSnapshot>>>,
    locales_seen: Arc<Mutex<Vec<LocaleSnapshot>>>,
    lifecycle_events: Arc<Mutex<Vec<WindowLifecycleEvent>>>,
    veto_next_close: Arc<AtomicBool>,
    allow_close_via_service: Arc<AtomicBool>,
    pending_close_cmds: Arc<Mutex<Vec<WindowCommand>>>,
}

impl HostAwareMockApp {
    fn new(surface_id: SurfaceId) -> Self {
        Self {
            surface_id,
            services: None,
            frame_buf: Vec::new(),
            themes_seen: Arc::new(Mutex::new(Vec::new())),
            locales_seen: Arc::new(Mutex::new(Vec::new())),
            lifecycle_events: Arc::new(Mutex::new(Vec::new())),
            veto_next_close: Arc::new(AtomicBool::new(false)),
            allow_close_via_service: Arc::new(AtomicBool::new(false)),
            pending_close_cmds: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn take_pending_close_cmds(&self) -> Vec<WindowCommand> {
        std::mem::take(&mut *self.pending_close_cmds.lock().unwrap())
    }
}

impl DesktopApp for HostAwareMockApp {
    fn generation(&self) -> u64 {
        1
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            let _ = tx.create_at(NodeId::ROOT);
            let _ = tx.create_at(NodeId::new(2, 0));
            tx.set_children(NodeId::ROOT, &[NodeId::new(2, 0)]);
            tx.commit_into(&mut changes);
        }
        self.frame_buf.clear();
        WireEncoder::default().encode(&store, &changes, &mut self.frame_buf);
        &self.frame_buf
    }

    fn dispatch_events(&mut self, _events: nativeview_abi::ValidatedEvents<'_>) -> bool {
        false
    }

    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }

    fn reload(&mut self, _path: &Path, _sid: SurfaceId) -> Result<u64, DesktopHostError> {
        Ok(1)
    }

    fn has_host_interface(&self) -> bool {
        true
    }

    fn bind_host_services(&mut self, services: Option<Arc<CoreHostServices>>) -> bool {
        self.services = services.clone();
        if let Some(svc) = services {
            let t_sink = Arc::clone(&self.themes_seen);
            let l_sink = Arc::clone(&self.locales_seen);
            let _ = SystemEnvBridge::subscribe_theme(svc.typed_events(), true, move |t| {
                t_sink.lock().unwrap().push(*t);
            });
            let _ = SystemEnvBridge::subscribe_locale(svc.typed_events(), true, move |l| {
                l_sink.lock().unwrap().push(l.clone());
            });
        }
        true
    }

    fn dispatch_host_event(&mut self, event: &DesktopHostEvent) -> bool {
        let mut intercepted_close = false;
        if let DesktopHostEvent::WindowLifecycle(events) = event {
            for ev in events {
                if let WindowLifecycleEvent::CloseRequested { surface_id } = *ev
                    && surface_id == self.surface_id
                {
                    if self.veto_next_close.swap(false, Ordering::SeqCst) {
                        self.pending_close_cmds.lock().unwrap().push(
                            WindowCommand::RespondCloseRequest {
                                surface_id,
                                allow: false,
                            },
                        );
                        intercepted_close = true;
                    } else if self.allow_close_via_service.swap(false, Ordering::SeqCst) {
                        self.pending_close_cmds.lock().unwrap().push(
                            WindowCommand::RespondCloseRequest {
                                surface_id,
                                allow: true,
                            },
                        );
                        intercepted_close = true;
                    }
                }
                self.lifecycle_events.lock().unwrap().push(ev.clone());
            }
        }
        intercepted_close
    }
}

#[test]
fn multi_window_service_roundtrip_modal_close_block_cascade_veto_and_theme_locale_pushes() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (_mem, services) = make_memory_services();
    let mut host = HeadlessMultiWindowHost::<u64, HostAwareMockApp>::with_host_services(
        Arc::clone(&services),
    );
    host.set_exit_on_primary_close(false);
    host.set_secondary_app_factory(|surface_id, _key, _props| Ok(HostAwareMockApp::new(surface_id)));

    let primary_app = HostAwareMockApp::new(SurfaceId::ROOT);
    let primary_themes = Arc::clone(&primary_app.themes_seen);
    let primary_locales = Arc::clone(&primary_app.locales_seen);
    let primary_events = Arc::clone(&primary_app.lifecycle_events);
    let veto_flag = Arc::clone(&primary_app.veto_next_close);
    let allow_flag = Arc::clone(&primary_app.allow_close_via_service);

    let primary_session = DesktopSession::new(
        primary_app,
        SurfaceId::ROOT,
        Viewport {
            width: 640.0,
            height: 480.0,
            scale_factor: 1.0,
        },
        ColorRgba::BLACK,
        false,
    );
    let primary_h = host
        .open_window(
            1,
            SurfaceId::ROOT,
            SurfacePresentation::PrimaryWindow(WindowDescriptor::new("Primary", 640.0, 480.0)),
            primary_session,
        )
        .unwrap();

    // 1. Initial bind replayed retained typed theme + locale AND OpenWindow delivered Opened+Focused.
    assert_eq!(primary_themes.lock().unwrap().len(), 1);
    assert_eq!(
        primary_themes.lock().unwrap()[0].color_scheme,
        Some(ColorScheme::Light)
    );
    assert_eq!(primary_locales.lock().unwrap().len(), 1);
    assert_eq!(primary_locales.lock().unwrap()[0].tag, "en-US");
    assert!(primary_events.lock().unwrap().iter().any(
        |e| matches!(e, WindowLifecycleEvent::Opened { surface_id, .. } if *surface_id == primary_h && *surface_id == SurfaceId::ROOT)
    ));

    // 2. Apply typed WindowCommands directly to open Modal, Sheet, Popover, and update title/bounds.
    let cmds = vec![
        WindowCommand::OpenWindow {
            surface_id: SurfaceId::new(2, 0),
            presentation: SurfacePresentation::SecondaryWindow {
                parent: Some(SurfaceId::ROOT),
                modal: true,
                descriptor: WindowDescriptor::new("Modal", 320.0, 200.0),
            },
        },
        WindowCommand::OpenWindow {
            surface_id: SurfaceId::new(3, 0),
            presentation: SurfacePresentation::Sheet {
                parent: SurfaceId::ROOT,
                descriptor: WindowDescriptor::new("Inspector Sheet", 300.0, 240.0),
            },
        },
        WindowCommand::OpenWindow {
            surface_id: SurfaceId::new(4, 0),
            presentation: SurfacePresentation::AnchoredFlyout {
                anchor: nativeview_interop::FlyoutAnchor::SurfaceRect {
                    surface_id: SurfaceId::new(3, 0),
                    rect: WindowRect::new(10.0, 10.0, 80.0, 24.0),
                },
                sizing: nativeview_interop::FlyoutSizing::Fixed,
                preferred_edge: nativeview_interop::FlyoutEdge::Auto,
                chrome: nativeview_interop::FlyoutChrome::FloatingPanel,
                dismiss: nativeview_interop::DismissPolicy::Transient,
                material: nativeview_interop::SurfaceMaterial::PopoverVibrancy,
                descriptor: WindowDescriptor::new("Tooltip Popover", 180.0, 120.0),
            },
        },
        WindowCommand::SetTitle {
            surface_id: primary_h,
            title: "Primary Renamed".into(),
        },
        WindowCommand::SetBounds {
            surface_id: primary_h,
            bounds: WindowRect::new(24.0, 48.0, 720.0, 540.0),
        },
    ];
    let results: Vec<_> = cmds
        .into_iter()
        .map(|cmd| host.apply_window_command(cmd, |s| u64::from(s.raw())))
        .collect();
    assert_eq!(results.len(), 5);
    let modal_h = results[0].as_ref().unwrap().unwrap();
    let sheet_h = results[1].as_ref().unwrap().unwrap();
    let popover_h = results[2].as_ref().unwrap().unwrap();
    assert_eq!(host.window_count(), 4);
    assert_eq!(
        host.window_manager().get(primary_h).unwrap().descriptor.title,
        "Primary Renamed"
    );
    assert!(primary_events.lock().unwrap().iter().any(|e| matches!(
        e,
        WindowLifecycleEvent::Resized { surface_id, width, height, .. }
            if *surface_id == primary_h && (*width - 720.0).abs() < 0.1 && (*height - 540.0).abs() < 0.1
    )));

    // 3. Modal parent close blocking works for both handle_close_requested and CloseWindow command.
    assert_eq!(
        host.handle_close_requested(1),
        Err(WindowError::BlockedByModalChild {
            target: primary_h,
            modal_child: modal_h,
        })
    );
    assert_eq!(
        host.apply_window_command(
            WindowCommand::CloseWindow { surface_id: primary_h },
            |s| u64::from(s.raw()),
        ),
        Err(WindowError::BlockedByModalChild {
            target: primary_h,
            modal_child: modal_h,
        })
    );
    assert_eq!(host.window_count(), 4);

    // 4. Close modal -> Primary receives Closed event directly.
    assert_eq!(
        host.apply_window_command(
            WindowCommand::CloseWindow { surface_id: modal_h },
            |s| u64::from(s.raw()),
        ),
        Ok(None)
    );
    assert_eq!(host.window_count(), 3);
    assert!(primary_events.lock().unwrap().iter().any(
        |e| matches!(e, WindowLifecycleEvent::Closed { surface_id } if *surface_id == modal_h && *surface_id == SurfaceId::new(2, 0))
    ));

    // 5. Live theme change (Dark) and per-window scale (2x on primary, 1x on siblings) stay isolated.
    let _ = host.route_scale_factor_changed(1, 2.0, Some((1440, 1080))).unwrap();
    let _ = host.simulate_theme_change(WinitTheme::Dark);
    assert_eq!(
        primary_themes.lock().unwrap().last().unwrap().color_scheme,
        Some(ColorScheme::Dark)
    );
    assert_eq!(
        services.theme_for_surface(SurfaceId::ROOT, 1.0).scale_factor_x100,
        200
    );
    assert_eq!(
        services.theme_for_surface(SurfaceId::new(3, 0), 1.0).scale_factor_x100,
        100
    );
    assert_eq!(
        services
            .slots()
            .get::<SystemEnvService>()
            .unwrap()
            .theme_snapshot()
            .unwrap()
            .color_scheme,
        Some(ColorScheme::Dark)
    );

    let rtl_locale = LocaleSnapshot {
        tag: "ar-EG".into(),
        language: "ar".into(),
        region: "EG".into(),
        text_direction: TextDirection::Rtl,
        uses_24h_clock: true,
        timezone: "Africa/Cairo".into(),
    };
    let _ = host.simulate_locale_change(rtl_locale.clone());
    assert_eq!(primary_locales.lock().unwrap().last().unwrap(), &rtl_locale);
    assert_eq!(
        services
            .slots()
            .get::<SystemEnvService>()
            .unwrap()
            .get_locale()
            .unwrap(),
        rtl_locale
    );

    // 6. App-driven CloseRequested VETO via RespondCloseRequest { allow: false }.
    veto_flag.store(true, Ordering::SeqCst);
    let veto_outcome = host.handle_close_requested(1).unwrap();
    assert!(veto_outcome.vetoed);
    assert_eq!(
        host.window_manager().get(primary_h).unwrap().lifecycle,
        WindowLifecycleState::ClosePending
    );
    let veto_cmds = host.window(1).unwrap().session.app().take_pending_close_cmds();
    for cmd in veto_cmds {
        assert_eq!(host.apply_window_command(cmd, |s| u64::from(s.raw())), Ok(None));
    }
    assert_eq!(
        host.window_manager().get(primary_h).unwrap().lifecycle,
        WindowLifecycleState::Open
    );
    assert_eq!(host.window_count(), 3);

    // 7. App-driven CloseRequested ALLOW cascades Popover + Sheet + Primary cleanly.
    allow_flag.store(true, Ordering::SeqCst);
    let allow_pending = host.handle_close_requested(1).unwrap();
    assert!(allow_pending.vetoed);
    let allow_cmds = host.window(1).unwrap().session.app().take_pending_close_cmds();
    for cmd in allow_cmds {
        assert_eq!(host.apply_window_command(cmd, |s| u64::from(s.raw())), Ok(None));
    }
    assert_eq!(host.window_count(), 0);
    assert!(host.window_manager().get(popover_h).is_none());
    assert!(host.window_manager().get(sheet_h).is_none());
    assert!(host.window_manager().get(primary_h).is_none());
}

#[test]
fn native_skia_host_services_delivers_typed_system_env_without_wire_codecs() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let services = SkiaHostServices::new();
    let system_env = services
        .slots()
        .get::<SystemEnvService>()
        .expect("system_env slot");
    let filesystem = services
        .slots()
        .get::<FilesystemService>()
        .expect("filesystem slot");
    let native_menu = services
        .slots()
        .get::<DesktopMenuService>()
        .expect("desktop_menu slot");
    let native_menu_caps = native_menu.capabilities().expect("native desktop menu caps");
    #[cfg(target_os = "macos")]
    assert!(native_menu_caps.has_app_menu_bar && native_menu_caps.has_native_context_menu);
    #[cfg(target_os = "windows")]
    assert!(
        !native_menu_caps.has_window_menu_bar
            && native_menu_caps.has_native_context_menu
            && native_menu_caps.has_system_tray
            && native_menu_caps.has_tray_anchor_rect
            && native_menu_caps.has_tray_split_clicks
    );
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let _ = native_menu_caps;

    let theme = system_env.theme_snapshot().expect("native theme");
    let locale = system_env.get_locale().expect("native locale");
    assert!(!locale.tag.is_empty());
    let cache = filesystem
        .standard_path(StandardPathKind::Cache)
        .expect("native cache dir");
    assert!(!cache.is_empty());

    assert_eq!(
        winit_theme_to_color_scheme(WinitTheme::Light),
        ColorScheme::Light
    );
    assert_eq!(
        winit_theme_to_color_scheme(WinitTheme::Dark),
        ColorScheme::Dark
    );

    assert_eq!(
        services
            .typed_events()
            .retained::<ThemeSnapshot>()
            .as_deref(),
        Some(&theme)
    );
    assert_eq!(
        services
            .typed_events()
            .retained::<LocaleSnapshot>()
            .as_deref(),
        Some(&locale)
    );

    // 1,000 live winit theme + scale updates MUST NOT accumulate in TypedEventBus's pull queue.
    for i in 0..1_000usize {
        let wt = if i % 2 == 0 {
            WinitTheme::Dark
        } else {
            WinitTheme::Light
        };
        let _ = services.update_global_theme_from_winit(wt);
        let _ = services.update_scale_factor_for_surface(
            SurfaceId::ROOT,
            SurfaceToken::new(SurfaceId::ROOT, 1),
            1.5 + (i % 2) as f32,
        );
    }
    assert_eq!(
        services.typed_events().queued_len(),
        0,
        "SkiaHostServices theme/scale updates must be notify-only with 0 pull-queue buildup"
    );

    // Verify native `NotificationsService` is wired into both `ServiceSlots` and Direct-FFI ops.
    let notifications_slot = services
        .slots()
        .get::<NotificationsService>()
        .expect("notifications slot");
    let (direct_binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let local_async = Arc::new(LocalAsyncTable::new());
    // SAFETY: `direct_binding` stays alive for the scope of this check.
    let direct_notifications =
        unsafe { DirectNotificationsClient::from_env(direct_binding.env(), local_async) }
            .expect("direct native notifications ops");
    let slot_perm = notifications_slot.check_permission();
    let direct_perm = direct_notifications.check_permission();
    #[cfg(target_os = "macos")]
    {
        assert_eq!(slot_perm, Ok(NotificationPermission::NotDetermined));
        assert_eq!(direct_perm, Ok(NotificationPermission::NotDetermined));
        assert_eq!(
            direct_notifications.cancel_all(),
            Err(nativeview_abi::NvModStatus::Unsupported)
        );
    }
    #[cfg(not(target_os = "macos"))]
    {
        assert_eq!(slot_perm, direct_perm);
    }
    assert!(notifications_slot.poll_events().unwrap().is_empty());
    assert!(direct_notifications.poll_events().unwrap().is_empty());
    assert_eq!(
        direct_notifications.cancel_notification(""),
        Err(nativeview_abi::NvModStatus::InvalidArg)
    );
}

#[test]
fn skia_host_services_refreshes_live_font_scale_on_theme_and_focus_regain() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mem_env = Arc::new(MemorySystemEnv::new());
    mem_env.set_theme(ThemeSnapshot {
        font_scale_x1000: 1000,
        ..ThemeSnapshot::default()
    });
    let slots = ServiceSlots::builder()
        .set_value(SystemEnvService::new(Arc::clone(&mem_env)))
        .build();
    let services = SkiaHostServices::with_slots_and_provider(
        slots,
        Arc::new(nativeview_host_services::HostServiceRegistry::new()),
    );
    assert_eq!(services.current_theme().font_scale_x1000, 1000);

    // Unchanged focus-regain is a no-op (zero extra repaints).
    assert!(!services.refresh_os_theme_on_focus());

    // Live OS text-scale change picked up on focus-regain.
    mem_env.set_theme(ThemeSnapshot {
        font_scale_x1000: 2000,
        ..ThemeSnapshot::default()
    });
    assert!(
        services.refresh_os_theme_on_focus(),
        "focus-regain must detect changed OS font_scale_x1000"
    );
    assert_eq!(services.current_theme().font_scale_x1000, 2000);

    // Live OS text-scale change also picked up on winit ThemeChanged.
    mem_env.set_theme(ThemeSnapshot {
        font_scale_x1000: 2500,
        ..ThemeSnapshot::default()
    });
    let changed = services.update_global_theme_from_winit(WinitTheme::Dark);
    let after_winit = services.current_theme();
    assert!(changed);
    assert_eq!(after_winit.font_scale_x1000, 2500);
    assert_eq!(after_winit.color_scheme, Some(ColorScheme::Dark));
}
