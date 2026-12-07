//! Desktop Skia window runner and headless CPU-Skia smoke verifier using pure-spec
//! `MemoryNotifications` over Direct-FFI (`OwnedHostOps<NvModNotificationsHostOps>`) so the
//! standalone showcase crate never links OS ObjC/C cores (`os_native_features_stay_opt_in_and_isolated_from_app_dylibs`)
//! and never spams the developer's desktop notification center during tests or smoke runs.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{
    get_direct_host_ops, ColorRgba, FrameId, NvDirectHostEnv, NvModStatus, OwnedHostOps,
    SurfaceId, SurfaceToken,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
};
use nativeview_notifications::{
    box_notifications_host_ops, MemoryNotifications, NotificationPermission,
    NotificationsAsyncBackend, NotificationsBackend, NvModNotificationsHostOps,
};

use crate::app::NotificationsShowcaseApp;
use crate::create_notifications_surface;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 760;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 560;

/// Builds a lightweight [`NvDirectHostEnv`] resolving ops from the process global Direct-FFI
/// registry (`DirectHostRegistry::global`), matching the live desktop Skia host path.
#[must_use]
pub fn global_direct_env(surface: SurfaceToken) -> NvDirectHostEnv {
    NvDirectHostEnv {
        surface,
        get_host_ops: Some(get_direct_host_ops),
        ..NvDirectHostEnv::EMPTY
    }
}

/// [`DesktopHostBridge`] registering a [`NotificationsAsyncBackend`] into Direct-FFI
/// (`NV_MOD_NOTIFICATIONS_SERVICE_ID`) and unregistering cleanly on drop.
pub struct NotificationsDesktopBridge {
    core: Arc<CoreHostServices>,
    _notifications_ops: OwnedHostOps<NvModNotificationsHostOps>,
}

impl NotificationsDesktopBridge {
    /// Creates a pure-spec bridge backed by an isolated [`MemoryNotifications`] registered in the
    /// process Direct-FFI ops table.
    pub fn try_new() -> Result<Self, NvModStatus> {
        Self::try_with_backend(Arc::new(MemoryNotifications::with_permission(
            NotificationPermission::Granted,
        )))
    }

    /// Creates a bridge backed by any [`NotificationsAsyncBackend`], returning the exact
    /// [`NvModStatus`] if global registration fails.
    pub fn try_with_backend<
        B: NotificationsBackend + NotificationsAsyncBackend + Send + Sync + 'static,
    >(
        backend: Arc<B>,
    ) -> Result<Self, NvModStatus> {
        let ops = box_notifications_host_ops(backend);
        let status = ops.register_global();
        if !status.is_ok() {
            return Err(status);
        }
        Ok(Self {
            core: CoreHostServices::new(),
            _notifications_ops: ops,
        })
    }
}

impl DesktopHostBridge for NotificationsDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }
}

/// Summary produced by [`run_notifications_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationsSmokeReport {
    pub rendered_non_blank: bool,
    pub post_pixels_distinct: bool,
    pub poll_pixels_distinct: bool,
    pub clear_pixels_distinct: bool,
}

/// Executes a headless CPU-Skia verification pass through [`NotificationsDesktopBridge`] against an
/// isolated [`MemoryNotifications`], confirming non-blank paint and pixel-distinct delivery,
/// event polling, and cancellation transitions.
pub fn run_notifications_smoke(
    screenshot_path: Option<&Path>,
) -> Result<NotificationsSmokeReport, String> {
    {
        let memory = Arc::new(MemoryNotifications::with_permission(
            NotificationPermission::Granted,
        ));
        let _bridge = NotificationsDesktopBridge::try_with_backend(Arc::clone(&memory))
            .map_err(|st| format!("register notifications Direct-FFI ops: {st:?}"))?;

        let mut app = ReactiveRuntimeApp::new(create_notifications_surface());
        let _ = app.bind_direct_host_sync(Some(global_direct_env(SurfaceToken::new(
            SurfaceId::ROOT,
            1,
        ))));

        let mut backend = SkiaBackend::new();
        let clear = ColorRgba::rgb(11, 16, 27);

        let initial = render_node_interior(
            app.surface_mut(),
            &mut backend,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "notifications-showcase-root",
            0,
        )?;
        if !has_non_uniform_pixels(&initial.rgba) {
            return Err("notifications showcase root rendered uniform/blank pixels".to_owned());
        }

        press_test_id(app.surface_mut(), "preset-actions")?;
        let after_post = render_node_interior(
            app.surface_mut(),
            &mut backend,
            FrameId(2),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "notifications-showcase-root",
            0,
        )?;
        if memory.active_notifications().len() != 1 {
            return Err("pressing preset-actions did not deliver notification".to_owned());
        }
        if after_post.rgba == initial.rgba {
            return Err("posting notification produced identical Skia pixels".to_owned());
        }

        memory
            .simulate_click("notif-actions", Some(0))
            .map_err(|st| format!("simulate_click failed: {st:?}"))?;
        press_test_id(app.surface_mut(), "action-poll-events")?;
        let after_poll = render_node_interior(
            app.surface_mut(),
            &mut backend,
            FrameId(3),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "notifications-showcase-root",
            0,
        )?;
        if after_poll.rgba == after_post.rgba {
            return Err("polling notification events produced identical Skia pixels".to_owned());
        }

        press_test_id(app.surface_mut(), "preset-critical")?;
        press_test_id(app.surface_mut(), "action-cancel-all")?;
        let after_clear = render_node_interior(
            app.surface_mut(),
            &mut backend,
            FrameId(4),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "notifications-showcase-root",
            0,
        )?;
        if !memory.active_notifications().is_empty() {
            return Err("pressing action-cancel-all did not clear MemoryNotifications".to_owned());
        }
        if after_clear.rgba == after_poll.rgba {
            return Err("cancelling all notifications produced identical Skia pixels".to_owned());
        }
    }

    if let Some(path) = screenshot_path {
        let bridge = NotificationsDesktopBridge::try_new()
            .map_err(|st| format!("register screenshot notifications Direct-FFI ops: {st:?}"))?;
        render_reactive_headless_screenshot_with_bridge(
            notifications_window_options(),
            path.to_path_buf(),
            Arc::new(bridge),
            NotificationsShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(NotificationsSmokeReport {
        rendered_non_blank: true,
        post_pixels_distinct: true,
        poll_pixels_distinct: true,
        clear_pixels_distinct: true,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive Notifications desktop showcase window.
#[must_use]
pub fn notifications_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Notifications Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the live interactive Skia desktop window backed by [`NotificationsDesktopBridge`].
pub fn run_notifications_desktop() -> Result<(), DesktopHostError> {
    let bridge = NotificationsDesktopBridge::try_new().map_err(|st| {
        DesktopHostError::Surface(format!("register notifications Direct-FFI ops: {st:?}"))
    })?;
    run_reactive_app_with_bridge(
        notifications_window_options(),
        Arc::new(bridge),
        NotificationsShowcaseApp::new,
    )
}
