//! Thin desktop shell capability bridge ([`SkiaHostServices`]) wiring the 10 native OS modules,
//! 7 Skia component table systems, `SkiaInspector`, `AccessKit`, and optional `Yoga` into
//! [`nativeview_backend_skia_desktop::DesktopHostBridge`].

use std::any::Any;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{OwnedHostOps, SurfaceId, SurfaceToken, NV_DIRECT_EVENT_FLAG_RETAINED};
use nativeview_app_scene::{
    AppSceneBackend, AppSceneService, HostAppScene, OsCloseAction, ResolvedStatusAnchor,
    ScreenRect,
};
use nativeview_backend_skia_desktop::{
    resolve_surface_token, scale_to_x100, A11yWindowAdapter, CoreHostServices, DebugOverlayHost,
    DesktopCloseAction, DesktopHostBridge, DesktopHostError, DesktopHostEvent, DesktopSceneCommand,
    ShellSkiaBackend, SurfaceOpenRequest, TextExchange, TransientOverlayHost, HostWakeEvent,
};
#[cfg(target_os = "macos")]
use nativeview_backend_skia_desktop::DesktopSurfaceRole;
use nativeview_camera::{register_camera_wire_bridge, CameraPreviewTable, NativeCamera};
use nativeview_camera_skia::{register_camera_skia, CameraFrameHub};
use nativeview_clipboard::{
    ClipboardService, FallbackClipboard, NativeClipboard, NativeDisplayHandle,
};
use nativeview_desktop_menu::{DesktopMenuBackend, DesktopMenuService, NativeDesktopMenu};
use nativeview_filesystem::{
    register_standard_path_assets, FilesystemService, NativeFilesystem,
};
use nativeview_haptics::{HapticsService, NativeHaptics};
use nativeview_notifications::{NativeNotifications, NotificationsService};
use nativeview_web_auth::{NativeWebAuth, WebAuthService};
use nativeview_share::{NativeShare, ShareService};
use nativeview_splash::SplashService;
use nativeview_splash_skia::SkiaSplashHost;
use nativeview_image_skia::{Image, ImageDragContributor, ImageMeasureHook, ImageSkiaSystem};
use nativeview_host_services::ServiceSlots;
use nativeview_interop::{AppPresence, SurfacePresentation, WindowRect};
use nativeview_layout::{DynLayoutEngine, TextDragContributor};
use nativeview_linking::{Link, LinkDragContributor, LinkingService, NativeLinking};
use nativeview_gestures::{GestureTable, RuntimeGestureEngine};
use nativeview_scroll_physics::{PlatformScrollPhysics, ScrollPhysics};
use nv_runtime::direct::nv_runtime_direct_event_sink;
use nativeview_secure_store::{NativeSecureStore, SecureStoreService};
use nativeview_store::NvTable;
use nativeview_svg_skia::{SvgHitTestHook, SvgMeasureHook, SvgSkiaSystem, SvgTable};
use nativeview_system_env::{
    emit_system_env_locale_changed, emit_system_env_theme_changed, ColorScheme, LocaleSnapshot,
    NativeSystemEnv, RawThemeSnapshot, SystemEnvBackend, SystemEnvBridge, SystemEnvService,
    ThemeSnapshot, EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID,
};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::window::{Theme as WinitTheme, Window};

use crate::a11y_adapter::AccessKitWinitAdapter;
#[cfg(target_os = "macos")]
use crate::adapters::map_material_to_mod;
use crate::adapters::{
    map_app_scene_command, map_bar_edge, map_presence_from_mod, map_presence_to_mod,
    screen_to_window_rect, ClipboardTextExchange, ContextMenuOverlayAdapter, SkiaInspectorOverlay,
};

/// Registers all optional Skia component table systems, the motion frame hooks (declarative
/// motion and the app's `MotionValues::global()` arena), scroll physics and the gesture engine on
/// `backend`.
pub(crate) fn register_shell_skia_capabilities(backend: &mut ShellSkiaBackend) {
    register_shell_skia_capabilities_with_motion(backend, nativeview_motion::MotionValues::global());
}

/// Registers all optional Skia component table systems and frame hooks using an explicit
/// [`nativeview_motion::MotionValues`] arena.
pub(crate) fn register_shell_skia_capabilities_with_motion(
    backend: &mut ShellSkiaBackend,
    motion_values: nativeview_motion::MotionValues,
) {
    let _ = CameraPreviewTable::slot();
    backend
        .register_table_system(ImageSkiaSystem::new()).register_table_system(nativeview_canvas_skia::CanvasSkiaSystem::new())
        .register_table_system(nativeview_glass_skia::GlassSkiaSystem::new()).register_table_system(nativeview_lottie_skia::LottieSkiaSystem::new()).register_table_system(nativeview_particles_skia::ParticlesSkiaSystem::new()).register_table_system(nativeview_shader_skia::ShaderSkiaSystem::new())
        .register_table_system(nativeview_charts_skia::ChartSkiaSystem).register_table_system(nativeview_progress_skia::ProgressSkiaSystem::new())
        .register_table_system(nativeview_gauge_skia::GaugeSkiaSystem).register_table_system(SvgSkiaSystem)
        .register_table_system(nativeview_text_input_skia::TextInputSkiaSystem::new()).register_table_system(nativeview_button_skia::ButtonSkiaSystem)
        .register_table_system(nativeview_checkbox_skia::CheckboxSkiaSystem).register_table_system(nativeview_slider_skia::SliderSkiaSystem)
        .register_table_system(nativeview_select_skia::SelectSkiaSystem).register_table_system(nativeview_date_picker_skia::DatePickerSkiaSystem).register_table_system(nativeview_segmented_control_skia::SegmentedControlSkiaSystem).register_table_system(nativeview_color_picker_skia::ColorPickerSkiaSystem).register_table_system(nativeview_context_menu_skia::ContextMenuSkiaSystem::new()).register_table_system(nativeview_stepper_skia::StepperSkiaSystem).register_table_system(nativeview_time_picker_skia::TimePickerSkiaSystem).register_table_system(nativeview_toggle_skia::ToggleSkiaSystem);
    backend.register_measure_hook(Image::slot(), Arc::new(ImageMeasureHook));
    backend.register_measure_hook(SvgTable::slot(), Arc::new(SvgMeasureHook));
    backend.register_measure_hook(nativeview_button::Button::slot(), Arc::new(nativeview_button::ButtonMeasureHook));
    backend.register_measure_hook(nativeview_checkbox::Checkbox::slot(), Arc::new(nativeview_checkbox::CheckboxMeasureHook));
    backend.register_measure_hook(nativeview_slider::Slider::slot(), Arc::new(nativeview_slider::SliderMeasureHook));
    backend.register_measure_hook(nativeview_select::Select::slot(), Arc::new(nativeview_select::SelectMeasureHook));
    backend.register_measure_hook(nativeview_date_picker::DatePicker::slot(), Arc::new(nativeview_date_picker::DatePickerMeasureHook)); backend.register_measure_hook(nativeview_segmented_control::SegmentedControl::slot(), Arc::new(nativeview_segmented_control::SegmentedControlMeasureHook)); backend.register_measure_hook(nativeview_color_picker::ColorPicker::slot(), Arc::new(nativeview_color_picker::ColorPickerMeasureHook)); backend.register_measure_hook(nativeview_stepper::Stepper::slot(), Arc::new(nativeview_stepper::StepperMeasureHook)); backend.register_measure_hook(nativeview_time_picker::TimePicker::slot(), Arc::new(nativeview_time_picker::TimePickerMeasureHook));
    backend.register_measure_hook(nativeview_toggle::Toggle::slot(), Arc::new(nativeview_toggle::ToggleMeasureHook));
    backend.register_measure_hook(nativeview_progress::Progress::slot(), Arc::new(nativeview_progress::ProgressMeasureHook));
    backend.register_hit_test_hook(SvgTable::slot(), Arc::new(SvgHitTestHook));
    backend.register_drag_contributor(Link::slot(), Arc::new(LinkDragContributor));
    backend.register_drag_contributor(Image::slot(), Arc::new(ImageDragContributor));
    backend.register_drag_contributor(nativeview_tables::tables::TextContent::slot(), Arc::new(TextDragContributor));
    backend.register_frame_hook(nativeview_motion::MotionDriver::new());
    backend.register_frame_hook(nativeview_motion::MotionValueHook::new(motion_values));
    let _ = ScrollPhysics::slot();
    backend.set_scroll_physics(Box::new(PlatformScrollPhysics::platform_default()));
    let _ = GestureTable::slot();
    backend.set_gesture_engine(Box::new(RuntimeGestureEngine::new()));
}

pub(crate) const fn winit_theme_to_color_scheme(theme: WinitTheme) -> ColorScheme {
    match theme { WinitTheme::Light => ColorScheme::Light, WinitTheme::Dark => ColorScheme::Dark }
}

pub(crate) fn theme_to_host_event(theme: ThemeSnapshot) -> DesktopHostEvent {
    DesktopHostEvent::DirectEvent {
        service_id: NV_MOD_SYSTEM_ENV_SERVICE_ID,
        event_id: EVENT_THEME_CHANGED,
        flags: NV_DIRECT_EVENT_FLAG_RETAINED,
        payload: theme.to_repr_c_bytes().to_vec(),
        reduce_animations: Some(theme.reduced_motion),
        font_scale_x1000: Some(theme.font_scale_x1000),
    }
}

pub(crate) struct SkiaSystemEnvBackend {
    pub(crate) theme: Mutex<ThemeSnapshot>,
    pub(crate) surface_scales: Mutex<BTreeMap<SurfaceId, u16>>,
    pub(crate) locale: Mutex<LocaleSnapshot>,
    pub(crate) live_source: Option<SystemEnvService>,
}

impl SystemEnvBackend for SkiaSystemEnvBackend {
    fn get_theme(&self) -> Result<RawThemeSnapshot, nativeview_abi::NvModStatus> {
        Ok(RawThemeSnapshot::from(*self.theme.lock().unwrap_or_else(|e| e.into_inner())))
    }
    fn get_locale(&self) -> Result<LocaleSnapshot, nativeview_abi::NvModStatus> {
        Ok(self.locale.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }
}

struct RegisteredOps<T: 'static>(OwnedHostOps<T>);
impl<T: 'static> Drop for RegisteredOps<T> {
    fn drop(&mut self) { self.0.unregister_global(); }
}

fn register_guard<T: Send + Sync + 'static>(ops: OwnedHostOps<T>) -> Box<dyn Any + Send + Sync> {
    let _ = ops.register_global();
    Box::new(RegisteredOps(ops))
}

fn register_direct_ops(slots: &ServiceSlots, native_camera: Option<&NativeCamera>) -> Vec<Box<dyn Any + Send + Sync>> {
    let mut guards = Vec::with_capacity(10);
    if let Some(s) = slots.get::<ClipboardService>() { guards.push(register_guard(s.host_ops())); }
    if let Some(s) = slots.get::<FilesystemService>() { guards.push(register_guard(s.host_ops())); }
    if let Some(s) = slots.get::<SecureStoreService>() { guards.push(register_guard(s.host_ops())); }
    if let Some(s) = slots.get::<LinkingService>() { guards.push(register_guard(s.host_ops())); }
    if let Some(s) = slots.get::<SystemEnvService>() { guards.push(register_guard(s.host_ops())); }
    if let Some(s) = slots.get::<HapticsService>() { guards.push(register_guard(s.host_ops())); }
    if let Some(s) = slots.get::<NotificationsService>() { guards.push(register_guard(s.host_ops())); }
    if let Some(s) = slots.get::<WebAuthService>() { guards.push(register_guard(s.host_ops())); }
    if let Some(s) = slots.get::<ShareService>() { guards.push(register_guard(s.host_ops())); }
    if let Some(s) = slots.get::<SplashService>() { guards.push(register_guard(s.host_ops())); }
    if let Some(s) = slots.get::<DesktopMenuService>() { guards.push(register_guard(s.host_ops())); }
    if let Some(cam) = native_camera {
        register_camera_wire_bridge();
        guards.push(register_guard(cam.to_owned_host_ops()));
    }
    if let Some(s) = slots.get::<AppSceneService>() { guards.push(register_guard(s.host_ops())); }
    guards
}

/// Composite host-capability bridge wiring all 10 native OS modules and 7 Skia component systems.
pub struct SkiaHostServices {
    pub(crate) core: Arc<CoreHostServices>,
    #[cfg(test)]
    pub(crate) slots: ServiceSlots,
    _direct_ops: Vec<Box<dyn Any + Send + Sync>>,
    pub(crate) app_scene: Arc<HostAppScene>,
    pub(crate) cached_env: Arc<SkiaSystemEnvBackend>,
    native_clipboard: Option<Arc<NativeClipboard>>,
    native_linking: Option<Arc<NativeLinking>>,
    linking_channel: Mutex<Option<String>>,
    native_notifications: Option<Arc<NativeNotifications>>,
    native_camera: Option<NativeCamera>,
    camera_frame_hub: Arc<CameraFrameHub>,
    splash: Arc<SkiaSplashHost>,
    pending_external_frame_wake: Arc<AtomicBool>,
    pinned_color_scheme: Option<ColorScheme>,
}

impl Drop for SkiaHostServices {
    fn drop(&mut self) {
        if let Some(notif) = &self.native_notifications { notif.set_event_sink(None); }
        if let Some(cam) = &self.native_camera {
            cam.set_frame_handler(None);
            cam.set_session_closed_handler(None);
            cam.set_event_sink(None);
        }
        self.camera_frame_hub.bind_waker(None);
        self.camera_frame_hub.clear();
    }
}

fn merge_os_theme(dst: &mut ThemeSnapshot, os: ThemeSnapshot) -> bool {
    let prev = *dst;
    dst.contrast = os.contrast;
    dst.reduced_motion = os.reduced_motion;
    dst.reduced_transparency = os.reduced_transparency;
    dst.accent_rgba = os.accent_rgba;
    dst.font_scale_x1000 = os.font_scale_x1000;
    *dst != prev
}

fn env_color_scheme_override() -> Option<ColorScheme> {
    ColorScheme::parse(&std::env::var("NV_COLOR_SCHEME").ok()?)
}

impl SkiaHostServices {
    #[cfg(test)]
    pub fn new() -> Arc<Self> { Self::with_launch_linking(None, Vec::new()) }

    pub fn with_launch_linking(linking_channel: Option<String>, launch_urls: Vec<String>) -> Arc<Self> {
        Self::with_launch_options(linking_channel, launch_urls, None)
    }

    pub fn with_launch_options(
        linking_channel: Option<String>,
        launch_urls: Vec<String>,
        pinned_color_scheme: Option<ColorScheme>,
    ) -> Arc<Self> {
        let effective_pin = pinned_color_scheme.or_else(env_color_scheme_override);
        let native_env = SystemEnvService::new(Arc::new(NativeSystemEnv::new()));
        let mut initial_theme = native_env.theme_snapshot().unwrap_or_default();
        if let Some(scheme) = effective_pin {
            initial_theme.color_scheme = Some(scheme);
        }
        let cached_env = Arc::new(SkiaSystemEnvBackend {
            theme: Mutex::new(initial_theme),
            surface_scales: Mutex::new(BTreeMap::new()),
            locale: Mutex::new(native_env.get_locale().unwrap_or_default()),
            live_source: Some(native_env),
        });
        let native_clipboard = Arc::new(NativeClipboard::new());
        let sink = nv_runtime_direct_event_sink();
        let native_linking = Arc::new(NativeLinking::with_event_sink(sink));
        native_linking.deliver_launch_urls(&launch_urls);
        let camera_frame_hub = Arc::new(CameraFrameHub::new());
        let native_camera = NativeCamera::with_event_sink(sink);
        let cam_hub = Arc::clone(&camera_frame_hub);
        native_camera.set_frame_handler(Some(Arc::new(move |sid, lease| { let _ = cam_hub.publish_session(sid, lease); })));
        let cam_hub_close = Arc::clone(&camera_frame_hub);
        native_camera.set_session_closed_handler(Some(Arc::new(move |sid| { let _ = cam_hub_close.remove_session(sid); })));
        let native_menu = Arc::new(NativeDesktopMenu::with_event_sink(sink));
        let app_scene = HostAppScene::new(sink);
        let menu_for_anchor = Arc::clone(&native_menu);
        app_scene.set_anchor_resolver(Some(Arc::new(move |tray_id| {
            let anchor = menu_for_anchor.get_tray_anchor_rect(tray_id).ok().flatten()?;
            Some(ResolvedStatusAnchor {
                rect: ScreenRect { x: anchor.x, y: anchor.y, width: anchor.width, height: anchor.height },
                bar_edge: map_bar_edge(anchor.bar_edge),
                display_id: nativeview_app_scene::coordinator::DisplayId(anchor.display_id),
            })
        })));
        let native_fs = Arc::new(NativeFilesystem::new());
        // `nv-path://data|cache|temp/...` (under this app's own directory, named after the
        // executable) and bundled `asset://...` for every resource consumer (images, ...).
        let app_dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.file_stem().and_then(|s| s.to_str()).map(str::to_owned));
        if let Some(app_dir) = app_dir
            && let Err(err) = register_standard_path_assets(Arc::clone(&native_fs), &app_dir)
        {
            eprintln!("nv-path:// disabled: app directory '{app_dir}': {err}");
        }
        let _ = nativeview_assets::register_bundle_assets();
        let native_notifications = Arc::new(NativeNotifications::with_event_sink(sink));
        let splash = Arc::new(SkiaSplashHost::from_env());
        let slots = ServiceSlots::builder()
            .set_value(ClipboardService::new(Arc::clone(&native_clipboard)))
            .set::<FilesystemService>(Arc::new(FilesystemService::new(native_fs)))
            .set::<SecureStoreService>(Arc::new(SecureStoreService::new(Arc::new(NativeSecureStore::new()))))
            .set_value(LinkingService::new(Arc::clone(&native_linking)))
            .set_value(SystemEnvService::new(Arc::clone(&cached_env)))
            .set::<HapticsService>(Arc::new(HapticsService::new(Arc::new(NativeHaptics::new()))))
            .set::<NotificationsService>(Arc::new(NotificationsService::new(Arc::clone(&native_notifications))))
            .set::<WebAuthService>(Arc::new(WebAuthService::new(Arc::new(NativeWebAuth::new()))))
            .set::<ShareService>(Arc::new(ShareService::new(Arc::new(NativeShare::new()))))
            .set::<SplashService>(Arc::new(SplashService::new(Arc::clone(&splash))))
            .set::<DesktopMenuService>(Arc::new(DesktopMenuService::new(Arc::clone(&native_menu))))
            .set_value(AppSceneService::new(Arc::clone(&app_scene)))
            .build();
        let svc = Self::assemble_with_splash(
            CoreHostServices::new(), slots, app_scene, cached_env,
            Some(native_clipboard), Some(native_linking), Some(native_notifications),
            Some(native_camera), camera_frame_hub, splash, true, effective_pin,
        );
        if let Some(ch) = linking_channel { *svc.linking_channel.lock().unwrap_or_else(|e| e.into_inner()) = Some(ch); }
        svc
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn assemble(
        core: Arc<CoreHostServices>, slots: ServiceSlots, app_scene: Arc<HostAppScene>,
        cached_env: Arc<SkiaSystemEnvBackend>, native_clipboard: Option<Arc<NativeClipboard>>,
        native_linking: Option<Arc<NativeLinking>>,
        native_notifications: Option<Arc<NativeNotifications>>, native_camera: Option<NativeCamera>,
        camera_frame_hub: Arc<CameraFrameHub>, register_ops: bool,
    ) -> Arc<Self> {
        Self::assemble_with_splash(
            core, slots, app_scene, cached_env, native_clipboard, native_linking,
            native_notifications, native_camera, camera_frame_hub,
            Arc::new(SkiaSplashHost::new()), register_ops, None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble_with_splash(
        core: Arc<CoreHostServices>, slots: ServiceSlots, app_scene: Arc<HostAppScene>,
        cached_env: Arc<SkiaSystemEnvBackend>, native_clipboard: Option<Arc<NativeClipboard>>,
        native_linking: Option<Arc<NativeLinking>>,
        native_notifications: Option<Arc<NativeNotifications>>, native_camera: Option<NativeCamera>,
        camera_frame_hub: Arc<CameraFrameHub>, splash: Arc<SkiaSplashHost>, register_ops: bool,
        pinned_color_scheme: Option<ColorScheme>,
    ) -> Arc<Self> {
        let initial_theme = *cached_env.theme.lock().unwrap_or_else(|e| e.into_inner());
        splash.set_dark_mode(initial_theme.color_scheme == Some(ColorScheme::Dark));
        splash.set_reduced_motion(initial_theme.reduced_motion);
        let initial_locale = cached_env.locale.lock().unwrap_or_else(|e| e.into_inner()).clone();
        SystemEnvBridge::publish_theme_snapshot(core.typed_events(), initial_theme);
        SystemEnvBridge::publish_locale_snapshot(core.typed_events(), initial_locale.clone());
        let direct_ops = if register_ops {
            let sink = nv_runtime_direct_event_sink();
            let _ = emit_system_env_theme_changed(sink, SurfaceToken::NULL, RawThemeSnapshot::from(initial_theme));
            let _ = emit_system_env_locale_changed(sink, SurfaceToken::NULL, initial_locale);
            register_direct_ops(&slots, native_camera.as_ref())
        } else { Vec::new() };
        Arc::new(Self {
            core, #[cfg(test)] slots, _direct_ops: direct_ops, app_scene, cached_env,
            native_clipboard, native_linking, linking_channel: Mutex::new(None),
            native_notifications, native_camera, camera_frame_hub, splash,
            pending_external_frame_wake: Arc::new(AtomicBool::new(false)),
            pinned_color_scheme,
        })
    }

    pub(crate) fn current_theme(&self) -> ThemeSnapshot {
        *self.cached_env.theme.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn theme_for_surface(&self, surface_id: SurfaceId, fallback_scale: f32) -> ThemeSnapshot {
        let mut snap = self.current_theme();
        snap.scale_factor_x100 = self
            .cached_env
            .surface_scales
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&surface_id)
            .copied()
            .unwrap_or_else(|| scale_to_x100(fallback_scale));
        snap
    }

    pub(crate) fn update_global_theme(&self, theme: WinitTheme) -> (ThemeSnapshot, bool) {
        let live = self.cached_env.live_source.as_ref().and_then(|s| s.theme_snapshot().ok());
        let (updated, changed) = {
            let mut g = self.cached_env.theme.lock().unwrap_or_else(|e| e.into_inner());
            let prev = *g;
            if let Some(os) = live { let _ = merge_os_theme(&mut g, os); }
            g.color_scheme = Some(self.pinned_color_scheme.unwrap_or_else(|| winit_theme_to_color_scheme(theme)));
            (*g, *g != prev)
        };
        self.splash.set_dark_mode(updated.color_scheme == Some(ColorScheme::Dark));
        self.splash.set_reduced_motion(updated.reduced_motion);
        SystemEnvBridge::publish_theme_snapshot(self.core.typed_events(), updated);
        (updated, changed)
    }

    #[cfg(target_os = "macos")]
    fn macos_nswindow(&self, window: &Window) -> *mut std::ffi::c_void {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(wh) = window.window_handle()
            && let RawWindowHandle::AppKit(h) = wh.as_raw()
        {
            // SAFETY: `h.ns_view` is a live `NSView*` owned by `window`.
            return unsafe { self.app_scene.platform().nswindow_from_nsview(h.ns_view.as_ptr()) };
        }
        std::ptr::null_mut()
    }
}

impl DesktopHostBridge for SkiaHostServices {
    fn core_services(&self) -> &Arc<CoreHostServices> { &self.core }

    fn attach_event_loop_proxy(&self, proxy: EventLoopProxy<HostWakeEvent>) {
        let wake_proxy = proxy.clone();
        let wake_cb: Arc<dyn Fn() + Send + Sync> = Arc::new(move || { let _ = wake_proxy.send_event(HostWakeEvent::AppWake); });
        self.core.attach_wake_sink(Arc::clone(&wake_cb));
        if let Some(link) = &self.native_linking { link.set_wake_callback(Some(wake_cb)); }
        let frame_proxy = proxy.clone();
        let pending_ext = Arc::clone(&self.pending_external_frame_wake);
        self.camera_frame_hub.bind_waker(Some(Arc::new(move || {
            if !pending_ext.swap(true, Ordering::AcqRel) {
                let _ = frame_proxy.send_event(HostWakeEvent::ExternalFrame);
            }
        })));
        let overlay_proxy = proxy.clone();
        self.core.attach_overlay_sink(Arc::new(move |owner_tag, flags| {
            let _ = overlay_proxy.send_event(HostWakeEvent::SetDebugOverlay { owner_tag, flags });
        }));
        self.app_scene.set_command_sink(Arc::new(move |cmd| {
            let _ = proxy.send_event(HostWakeEvent::SceneCommand(Box::new(map_app_scene_command(cmd))));
        }));
    }

    fn clear_external_frame_wake(&self) { self.pending_external_frame_wake.store(false, Ordering::Release); }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        register_shell_skia_capabilities(backend);
        let _ = register_camera_skia(backend.table_registry_mut(), Arc::clone(&self.camera_frame_hub));
    }

    fn create_debug_overlay(&self) -> Box<dyn DebugOverlayHost> {
        Box::new(SkiaInspectorOverlay::with_splash(Arc::clone(&self.splash)))
    }

    fn create_transient_overlay(
        &self,
        backend: &mut ShellSkiaBackend,
    ) -> Option<Box<dyn TransientOverlayHost>> {
        let sys = nativeview_context_menu_skia::ContextMenuSkiaSystem::new();
        backend.register_table_system(sys.clone());
        Some(Box::new(ContextMenuOverlayAdapter::new(sys)))
    }

    fn create_text_exchange(&self) -> Box<dyn TextExchange> {
        match &self.native_clipboard {
            Some(cb) => Box::new(ClipboardTextExchange(FallbackClipboard::new(Arc::clone(cb)))),
            None => nativeview_backend_skia_desktop::default_text_exchange(),
        }
    }

    fn create_a11y_adapter(
        &self,
        event_loop: &ActiveEventLoop,
        window: &Window,
        proxy: EventLoopProxy<HostWakeEvent>,
    ) -> Box<dyn A11yWindowAdapter> {
        Box::new(AccessKitWinitAdapter::new(event_loop, window, proxy))
    }

    fn attach_win32_input_pane(
        &self,
        window: &Window,
        window_id: winit::window::WindowId,
        proxy: EventLoopProxy<HostWakeEvent>,
    ) -> Option<Box<dyn Any>> {
        #[cfg(target_os = "windows")]
        {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(wh) = window.window_handle()
                && let RawWindowHandle::Win32(h) = wh.as_raw()
            {
                let hwnd = h.hwnd.get() as *mut core::ffi::c_void;
                // SAFETY: `hwnd` belongs to `window`, and `SurfaceWindow` drops `_input_pane_guard` before `window`.
                let obs = unsafe {
                    nativeview_app_scene::WinInputPaneObserver::attach(hwnd, move |insets| {
                        let _ = proxy.send_event(HostWakeEvent::KeyboardInsets { window_id, insets });
                    })
                }?;
                return Some(Box::new(obs));
            }
        }
        #[cfg(not(target_os = "windows"))]
        let _ = (window, window_id, proxy);
        None
    }

    fn build_alt_layout_engine(&self) -> Result<DynLayoutEngine, DesktopHostError> {
        #[cfg(feature = "yoga")]
        { Ok(Box::new(nativeview_layout_yoga::YogaLayoutEngine::new())) }
        #[cfg(not(feature = "yoga"))]
        { Err(DesktopHostError::Layout("layout engine 'yoga' requires compiling `nativeview-skia-shell` with `--features yoga`".to_string())) }
    }

    fn on_event_loop_created(&self, event_loop: &EventLoop<HostWakeEvent>) -> Option<Box<dyn Any>> {
        let clip_guard = self.native_clipboard.as_ref().and_then(|cb| {
            let handle = match event_loop.display_handle().ok()?.as_raw() {
                RawDisplayHandle::Wayland(h) => NativeDisplayHandle::Wayland(h.display.as_ptr()),
                RawDisplayHandle::Xlib(_) | RawDisplayHandle::Xcb(_) => NativeDisplayHandle::X11,
                _ => return None,
            };
            // SAFETY: Guard drops inside `DesktopWindowHost::run` strictly before `event_loop`.
            Some(unsafe { NativeClipboard::bind_display_guard(cb, handle) })
        });
        let ch = self.linking_channel.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let linking_guard = self.native_linking.as_ref().map(|l| NativeLinking::install_os_deep_link_guard_with_channel(l, ch.as_deref()));
        Some(Box::new((clip_guard, linking_guard)))
    }

    fn on_host_drop(&self) { self.camera_frame_hub.bind_waker(None); }
    fn requested_presence(&self) -> AppPresence { map_presence_from_mod(self.app_scene.requested_presence()) }
    fn register_initial_surface(&self, sid: SurfaceId, key: &str, pres: SurfacePresentation, presence: AppPresence) {
        let _ = self.app_scene.register_initial_surface(sid, key, pres, map_presence_to_mod(presence));
    }
    fn request_os_close(&self, surface_id: SurfaceId) -> DesktopCloseAction {
        match self.app_scene.request_os_close(surface_id) {
            OsCloseAction::BlockedByModal(m) => DesktopCloseAction::BlockedByModal(m),
            OsCloseAction::Hibernate => DesktopCloseAction::Hibernate,
            OsCloseAction::CloseRequested => DesktopCloseAction::CloseRequested,
            OsCloseAction::Ignore => DesktopCloseAction::Ignore,
        }
    }
    fn is_close_pending(&self, sid: SurfaceId) -> bool { self.app_scene.is_close_pending(sid) }
    fn respond_close_request(&self, sid: SurfaceId, allow: bool) { let _ = self.app_scene.respond_close_request(sid.raw(), allow); }
    fn on_os_surface_closed(&self, sid: SurfaceId) { let _ = self.app_scene.on_os_surface_closed(sid); }
    fn on_os_surface_focused(&self, sid: SurfaceId, focused: bool) -> Result<(), SurfaceId> { self.app_scene.on_os_surface_focused(sid, focused) }
    fn on_os_surface_bounds_changed(&self, sid: SurfaceId, b: WindowRect, scale: f32) {
        self.app_scene.on_os_surface_bounds_changed(sid, ScreenRect::new(b.x, b.y, b.width, b.height), scale);
    }
    fn window_bounds(&self, sid: SurfaceId) -> Option<WindowRect> { self.app_scene.window_bounds(sid).map(screen_to_window_rect) }
    fn active_modal_blocker(&self, sid: SurfaceId) -> Option<SurfaceId> { self.app_scene.active_modal_blocker(sid) }
    fn handle_transient_dismiss(&self, sid: SurfaceId, esc: bool, pt: Option<(f32, f32)>) -> Option<DesktopSceneCommand> {
        self.app_scene.handle_transient_dismiss(sid, esc, pt).map(map_app_scene_command)
    }
    fn compute_flyout_bounds_for_size(&self, sid: SurfaceId, w: f32, h: f32) -> Option<WindowRect> {
        self.app_scene.compute_flyout_bounds_for_size(sid, w, h).map(screen_to_window_rect)
    }
    fn should_exit_on_last_window_closed(&self) -> bool { self.app_scene.should_exit_on_last_window_closed() }
    fn quit_requested(&self) -> bool { self.app_scene.quit_requested() }

    fn apply_flyout_window_polish(&self, window: &Window, spec: &SurfaceOpenRequest, bounds: WindowRect) {
        #[cfg(target_os = "macos")]
        {
            let ns_window = self.macos_nswindow(window);
            if !ns_window.is_null() {
                let floating = matches!(
                    spec.role,
                    DesktopSurfaceRole::AnchoredFlyout | DesktopSurfaceRole::FloatingPanel | DesktopSurfaceRole::PictureInPicture
                );
                let p = self.app_scene.platform();
                // SAFETY: `ns_window` is the live `NSWindow*` backing `window`.
                unsafe {
                    p.configure_nswindow_for_flyout(ns_window, map_material_to_mod(spec.material), spec.follow_active_space, floating);
                    if spec.role == DesktopSurfaceRole::AnchoredFlyout {
                        p.set_nswindow_position_top_left(ns_window, bounds.x, bounds.y, bounds.width, bounds.height);
                    }
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (window, spec, bounds);
    }

    fn reposition_flyout_window(&self, window: &Window, bounds: WindowRect) -> bool {
        #[cfg(target_os = "macos")]
        {
            let ns_window = self.macos_nswindow(window);
            if !ns_window.is_null() {
                // SAFETY: `ns_window` is the live `NSWindow*` backing `window`.
                unsafe {
                    self.app_scene.platform().set_nswindow_position_top_left(
                        ns_window, bounds.x, bounds.y, bounds.width, bounds.height,
                    );
                }
                return true;
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (window, bounds);
        false
    }

    fn current_global_theme_event(&self) -> Option<DesktopHostEvent> { Some(theme_to_host_event(self.current_theme())) }
    fn publish_global_theme_direct(&self) {
        let _ = emit_system_env_theme_changed(
            nv_runtime_direct_event_sink(),
            SurfaceToken::NULL,
            RawThemeSnapshot::from(self.current_theme()),
        );
    }
    fn update_global_theme_from_winit(&self, theme: WinitTheme) -> bool { self.update_global_theme(theme).1 }
    fn refresh_os_theme_on_focus(&self) -> bool {
        let Some(os) = self.cached_env.live_source.as_ref().and_then(|s| s.theme_snapshot().ok()) else { return false; };
        let updated = {
            let mut g = self.cached_env.theme.lock().unwrap_or_else(|e| e.into_inner());
            if !merge_os_theme(&mut g, os) { return false; }
            *g
        };
        self.splash.set_dark_mode(updated.color_scheme == Some(ColorScheme::Dark));
        self.splash.set_reduced_motion(updated.reduced_motion);
        SystemEnvBridge::publish_theme_snapshot(self.core.typed_events(), updated);
        true
    }
    #[cfg(target_os = "windows")]
    fn set_primary_window(&self, window: Option<&Window>) {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let hwnd = window.and_then(|w| match w.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
            _ => None,
        });
        self.app_scene.platform().set_owner_hwnd(hwnd.unwrap_or_default());
    }

    fn register_surface_scale(&self, surface_id: SurfaceId, scale_factor: f32) {
        self.cached_env.surface_scales.lock().unwrap_or_else(|e| e.into_inner()).insert(surface_id, scale_to_x100(scale_factor));
    }
    fn remove_surface_scale(&self, surface_id: SurfaceId) {
        self.cached_env.surface_scales.lock().unwrap_or_else(|e| e.into_inner()).remove(&surface_id);
    }
    fn publish_theme_for_surface(&self, surface_id: SurfaceId, token: SurfaceToken, fallback_scale: f32) -> Option<DesktopHostEvent> {
        let snap = self.theme_for_surface(surface_id, fallback_scale);
        let _ = emit_system_env_theme_changed(
            nv_runtime_direct_event_sink(),
            resolve_surface_token(surface_id, token),
            RawThemeSnapshot::from(snap),
        );
        Some(theme_to_host_event(snap))
    }
    fn update_scale_factor_for_surface(&self, surface_id: SurfaceId, token: SurfaceToken, scale_factor: f32) -> Option<DesktopHostEvent> {
        let next_x100 = scale_to_x100(scale_factor);
        {
            let mut scales = self.cached_env.surface_scales.lock().unwrap_or_else(|e| e.into_inner());
            if scales.get(&surface_id).copied() == Some(next_x100) { return None; }
            scales.insert(surface_id, next_x100);
        }
        self.publish_theme_for_surface(surface_id, token, scale_factor)
    }
}
