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
use nativeview_clipboard::{ClipboardService, DirectClipboardClient, MemoryClipboard};
use nativeview_desktop_menu::{
    DesktopMenuCapabilities, DesktopMenuService, DirectDesktopMenuClient,
    MemoryDesktopMenu, MenuBuilder, MenuItemPatch,
};
use nativeview_engine::{Viewport, WakeBridge};
use nativeview_filesystem::{
    DirectFilesystemClient, FilesystemService, MemoryFilesystem,
    StandardPathKind,
};
use nativeview_haptics::{
    DirectHapticsClient, HapticsService, ImpactStyle, MemoryHaptics,
    NotificationHaptic,
};
use nativeview_notifications::{
    DirectNotificationsClient, MemoryNotifications, NotificationAction, NotificationEventKind,
    NotificationPermission, NotificationRequest, NotificationUrgency,
    NotificationsService,
};
use nativeview_host_services::{
    FfiHostServices, HostServiceProvider, MemoryHostServices, ServiceError, ServiceSlots,
};
use nativeview_interop::{
    NvChannelBus, SurfacePresentation, WindowCommand, WindowDescriptor, WindowError,
    WindowLifecycleEvent, WindowLifecycleState, WindowRect,
};
use nativeview_linking::{DirectLinkingClient, LinkingService, MemoryLinking};
use nv_runtime::direct::{next_global_reload_gen, DirectSurfaceBinding};
use nativeview_secure_store::{
    DirectSecureStoreClient, MemorySecureStore, SecureStoreService,
};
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
        .schedule_or_show(
            NotificationRequest::new("skia-test-1", "Build Complete")
                .body("All checks green")
                .subtitle("Skia")
                .tag("ci")
                .urgency(NotificationUrgency::Normal)
                .action(NotificationAction::button("open", "Open")),
        )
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

mod lifecycle;
