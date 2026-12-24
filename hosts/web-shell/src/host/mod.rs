//! Thin `hosts/web-shell` composition wiring enabled browser capability modules through
//! Direct-First Hybrid FFI (`NV_IFACE_DIRECT_HOST = 6` + [`ServiceSlots`]) and lean
//! `NV_IFACE_HOST = 5`, backed by [`nativeview_backend_web_runtime`].

use std::any::{Any, TypeId};
use std::sync::Arc;
#[cfg(feature = "inspector")]
use std::sync::Mutex;

#[cfg(feature = "inspector")]
use nativeview_abi::{METHOD_WINDOW_SET_INSPECTOR, SERVICE_WINDOW};
use nativeview_abi::{NvDirectEventSink, NvDirectHostEnv, SurfaceId, SurfaceToken};
#[cfg(feature = "host-app-scene")]
use nativeview_app_scene::{AppSceneService, box_app_scene_host_ops};
#[cfg(feature = "host-app-scene")]
use nativeview_app_scene_web::WebAppScene;
#[cfg(feature = "inspector")]
use nativeview_backend_web_runtime::lock_unpoisoned;
use nativeview_backend_web_runtime::{DirectOpsEntry, OwnedHostBridge, WebDirectCompletion, WebDirectEvent, WebDirectState, next_web_surface_gen};
#[cfg(feature = "host-camera")]
use nativeview_camera::CameraService;
#[cfg(feature = "host-camera")]
use nativeview_camera_web::{WebCamera, WebCameraEvents, subscribe_web_camera, web_camera, web_camera_host_ops};
#[cfg(feature = "host-clipboard")]
use nativeview_clipboard::ClipboardService;
#[cfg(feature = "host-clipboard")]
use nativeview_clipboard_web::{WebClipboard, web_clipboard, web_clipboard_host_ops};
#[cfg(feature = "host-desktop-menu")]
use nativeview_desktop_menu::{DesktopMenuService, box_desktop_menu_host_ops};
#[cfg(feature = "host-desktop-menu")]
use nativeview_desktop_menu_web::WebDesktopMenu;
#[cfg(feature = "host-filesystem")]
use nativeview_filesystem::FilesystemService;
#[cfg(feature = "host-filesystem")]
use nativeview_filesystem_web::{web_filesystem, web_filesystem_host_ops};
#[cfg(feature = "host-haptics")]
use nativeview_haptics::{HapticsService, box_haptics_host_ops};
#[cfg(feature = "host-haptics")]
use nativeview_haptics_web::WebHaptics;
use nativeview_host_services::{CompletionSink, HostCallbackBridge, HostEvent, HostServiceProvider, HostServiceRegistry, InvokeResult, ServiceError, ServiceSlots, TypedEventBus};

#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub(crate) mod probe_hooks;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
#[cfg(feature = "host-linking")]
use nativeview_linking::LinkingService;
#[cfg(feature = "host-linking")]
use nativeview_linking_web::{WebLinking, web_linking_host_ops};
#[cfg(feature = "host-share")]
use nativeview_share::ShareService;
#[cfg(feature = "host-share")]
use nativeview_share_web::{web_share, web_share_host_ops};
#[cfg(feature = "host-splash")]
use nativeview_splash::SplashService;
#[cfg(feature = "host-splash")]
use nativeview_splash_web::{web_splash, web_splash_host_ops};
use nativeview_system_env::SystemEnvService;
use nativeview_system_env_web::{WebSystemEnv, web_system_env_host_ops};
#[cfg(feature = "host-video")]
use nativeview_video::VideoService;
#[cfg(feature = "host-video")]
use nativeview_video_web::{VideoWebSystem, WebVideo, WebVideoEvents, subscribe_web_video, web_video, web_video_host_ops};
#[cfg(feature = "host-web-auth")]
use nativeview_web_auth::WebAuthService;
#[cfg(feature = "host-web-auth")]
use nativeview_web_auth_web::{web_web_auth, web_web_auth_host_ops};
#[cfg(feature = "host-webview")]
use nativeview_webview::WebViewService;
#[cfg(feature = "host-webview")]
use nativeview_webview_web::{WebViewWebSystem, WebWebView, WebWebViewEvents, subscribe_web_web_view, web_web_view, web_web_view_host_ops};

/// Composite browser host-capability service bound to web-hosted NV apps.
pub struct WebHostServices {
    registry: HostServiceRegistry,
    direct: Arc<WebDirectState>,
    slots: ServiceSlots,
    #[cfg(feature = "host-app-scene")]
    app_scene: Arc<WebAppScene>,
    #[cfg(feature = "host-camera")]
    camera: Arc<WebCamera>,
    #[cfg(feature = "host-camera")]
    _camera_events: Option<WebCameraEvents>,
    #[cfg(feature = "host-clipboard")]
    clipboard: Arc<WebClipboard>,
    system_env: Arc<WebSystemEnv>,
    #[cfg(target_arch = "wasm32")]
    _system_env_events: Option<nativeview_hybrid_web::EventSubscription>,
    #[cfg(feature = "host-webview")]
    webview: Arc<WebWebView>,
    #[cfg(feature = "host-webview")]
    _webview_events: Option<WebWebViewEvents>,
    #[cfg(feature = "host-video")]
    video: Arc<WebVideo>,
    #[cfg(feature = "host-video")]
    _video_events: Option<WebVideoEvents>,
    #[cfg(feature = "inspector")]
    pending_inspector: Mutex<Option<Option<u8>>>,
    #[cfg(feature = "inspector")]
    inspector_wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl WebHostServices {
    pub fn new() -> Arc<Self> {
        Self::new_for_surface(SurfaceToken::new(SurfaceId::ROOT, next_web_surface_gen()))
    }
    pub fn new_for_surface(surface: SurfaceToken) -> Arc<Self> {
        Self::with_components(
            surface,
            #[cfg(feature = "host-app-scene")] Arc::new(WebAppScene::new()),
            #[cfg(feature = "host-clipboard")] web_clipboard(),
            Arc::new(WebSystemEnv::default()),
        )
    }
    #[cfg(feature = "host-clipboard")]
    pub fn headless(clipboard: Arc<WebClipboard>, system_env: Arc<WebSystemEnv>) -> Arc<Self> {
        Self::headless_for_surface(SurfaceToken::new(SurfaceId::ROOT, next_web_surface_gen()), clipboard, system_env)
    }
    #[cfg(feature = "host-clipboard")]
    pub fn headless_for_surface(surface: SurfaceToken, clipboard: Arc<WebClipboard>, system_env: Arc<WebSystemEnv>) -> Arc<Self> {
        Self::with_components(
            surface,
            #[cfg(feature = "host-app-scene")] Arc::new(WebAppScene::headless()),
            clipboard,
            system_env,
        )
    }

    fn with_components(
        surface: SurfaceToken,
        #[cfg(feature = "host-app-scene")] app_scene: Arc<WebAppScene>,
        #[cfg(feature = "host-clipboard")] clipboard: Arc<WebClipboard>,
        system_env: Arc<WebSystemEnv>,
    ) -> Arc<Self> {
        let mut ops: Vec<Box<dyn DirectOpsEntry>> = vec![Box::new(web_system_env_host_ops(Arc::clone(&system_env)))];
        let mut slots = ServiceSlots::builder().set_value(SystemEnvService::new(Arc::clone(&system_env)));
        #[cfg(feature = "host-app-scene")]
        { ops.push(Box::new(box_app_scene_host_ops(Arc::clone(&app_scene)))); slots = slots.set_value(AppSceneService::new(Arc::clone(&app_scene))); }
        #[cfg(feature = "host-camera")]
        let camera = { let c = web_camera(); ops.push(Box::new(web_camera_host_ops(Arc::clone(&c)))); slots = slots.set_value(CameraService::new(Arc::clone(&c))); c };
        #[cfg(feature = "host-clipboard")]
        { ops.push(Box::new(web_clipboard_host_ops(Arc::clone(&clipboard)))); slots = slots.set_value(ClipboardService::new(Arc::clone(&clipboard))); }
        #[cfg(feature = "host-linking")]
        { let l = Arc::new(WebLinking::default()); ops.push(Box::new(web_linking_host_ops(Arc::clone(&l)))); slots = slots.set_value(LinkingService::new(l)); }
        #[cfg(feature = "host-share")]
        { let s = web_share(); ops.push(Box::new(web_share_host_ops(Arc::clone(&s)))); slots = slots.set::<ShareService>(Arc::new(ShareService::new(s))); }
        #[cfg(feature = "host-filesystem")]
        { let f = web_filesystem(); ops.push(Box::new(web_filesystem_host_ops(Arc::clone(&f)))); slots = slots.set_value(FilesystemService::new(f)); }
        #[cfg(feature = "host-splash")]
        { let s = web_splash(); ops.push(Box::new(web_splash_host_ops(Arc::clone(&s)))); slots = slots.set::<SplashService>(Arc::new(SplashService::new(s))); }
        #[cfg(feature = "host-haptics")]
        { let h = Arc::new(WebHaptics::default()); ops.push(Box::new(box_haptics_host_ops(Arc::clone(&h)))); slots = slots.set::<HapticsService>(Arc::new(HapticsService::new(h))); }
        #[cfg(feature = "host-desktop-menu")]
        { let d = Arc::new(WebDesktopMenu::new()); ops.push(Box::new(box_desktop_menu_host_ops(Arc::clone(&d)))); slots = slots.set::<DesktopMenuService>(Arc::new(DesktopMenuService::new(d))); }
        #[cfg(feature = "host-webview")]
        let webview = { let w = web_web_view(); ops.push(Box::new(web_web_view_host_ops(Arc::clone(&w)))); slots = slots.set::<WebViewService>(Arc::new(WebViewService::new(Arc::clone(&w)))); w };
        #[cfg(feature = "host-video")]
        let video = { let v = web_video(); ops.push(Box::new(web_video_host_ops(Arc::clone(&v)))); slots = slots.set::<VideoService>(Arc::new(VideoService::new(Arc::clone(&v)))); v };
        #[cfg(feature = "host-web-auth")]
        { let a = web_web_auth(); ops.push(Box::new(web_web_auth_host_ops(Arc::clone(&a)))); slots = slots.set::<WebAuthService>(Arc::new(WebAuthService::new(a))); }
        let direct = WebDirectState::new(surface, ops);
        #[cfg(feature = "host-app-scene")]
        app_scene.set_event_sink(Some(direct.event_sink()));
        #[cfg(any(feature = "host-camera", feature = "host-webview", feature = "host-video"))]
        let surface_tok = direct.direct_env().surface;
        #[cfg(feature = "host-camera")]
        let _camera_events = subscribe_web_camera(&camera, direct.event_sink(), surface_tok).ok();
        #[cfg(feature = "host-webview")]
        let _webview_events = subscribe_web_web_view(&webview, direct.event_sink(), surface_tok).ok();
        #[cfg(feature = "host-video")]
        let _video_events = subscribe_web_video(&video, direct.event_sink(), surface_tok).ok();
        #[cfg(target_arch = "wasm32")]
        let _system_env_events = nativeview_system_env_web::WebSystemEnvHost::subscribe(direct.event_sink(), surface).ok();
        Arc::new(Self {
            registry: HostServiceRegistry::new(), direct, slots: slots.build(),
            #[cfg(feature = "host-app-scene")] app_scene,
            #[cfg(feature = "host-camera")] camera,
            #[cfg(feature = "host-camera")] _camera_events,
            #[cfg(feature = "host-clipboard")] clipboard,
            system_env,
            #[cfg(target_arch = "wasm32")] _system_env_events,
            #[cfg(feature = "host-webview")] webview,
            #[cfg(feature = "host-webview")] _webview_events,
            #[cfg(feature = "host-video")] video,
            #[cfg(feature = "host-video")] _video_events,
            #[cfg(feature = "inspector")] pending_inspector: Mutex::new(None),
            #[cfg(feature = "inspector")] inspector_wake: Mutex::new(None),
        })
    }

    pub fn into_bridge(self: &Arc<Self>) -> HostCallbackBridge<Arc<Self>> { HostCallbackBridge::new(Arc::clone(self)) }
    pub fn direct_env(&self) -> NvDirectHostEnv { self.direct.direct_env() }
    pub fn direct_event_sink(&self) -> NvDirectEventSink { self.direct.event_sink() }
    pub fn service_slots(&self) -> &ServiceSlots { &self.slots }
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn direct_state(&self) -> &Arc<WebDirectState> { &self.direct }
    pub(crate) fn drain_direct_into(&self, comps: &mut Vec<WebDirectCompletion>, evs: &mut Vec<WebDirectEvent>) -> usize {
        self.direct.drain_into(comps, evs)
    }
    #[cfg(feature = "host-app-scene")]
    pub fn app_scene(&self) -> &Arc<WebAppScene> { &self.app_scene }
    #[cfg(feature = "host-camera")]
    pub fn camera(&self) -> &Arc<WebCamera> { &self.camera }
    #[cfg(feature = "host-clipboard")]
    pub fn clipboard(&self) -> &Arc<WebClipboard> { &self.clipboard }
    pub fn system_env(&self) -> &Arc<WebSystemEnv> { &self.system_env }
    #[cfg(feature = "host-webview")]
    pub fn webview(&self) -> &Arc<WebWebView> { &self.webview }
    #[cfg(feature = "host-video")]
    pub fn video(&self) -> &Arc<WebVideo> { &self.video }
    pub fn completion_sink(&self) -> &CompletionSink { self.registry.completion_sink() }
    pub fn cancel_pending(&self) -> usize { self.direct.cancel_pending() + self.registry.cancel_pending() }
    pub fn notify_surface_teardown(&self) { self.direct.notify_surface_teardown(); }
    #[cfg(all(target_arch = "wasm32", feature = "inspector"))]
    pub(crate) fn set_inspector_wake(&self, wake: Option<Arc<dyn Fn() + Send + Sync>>) { *lock_unpoisoned(&self.inspector_wake) = wake; }
    #[cfg(feature = "inspector")]
    pub fn take_pending_inspector(&self) -> Option<Option<u8>> { lock_unpoisoned(&self.pending_inspector).take() }

    #[cfg(feature = "inspector")]
    fn handle_window_inspector(&self, request: &[u8]) -> Result<InvokeResult, ServiceError> {
        if request.len() > 1 { return Err(ServiceError::InvalidArg("METHOD_WINDOW_SET_INSPECTOR expects 0 or 1 byte".to_owned())); }
        *lock_unpoisoned(&self.pending_inspector) = Some(request.first().copied());
        if let Some(cb) = lock_unpoisoned(&self.inspector_wake).clone() { cb(); }
        Ok(InvokeResult::Ready(Vec::new().into()))
    }
}

impl Drop for WebHostServices {
    fn drop(&mut self) {
        #[cfg(feature = "host-app-scene")]
        self.app_scene.set_event_sink(None);
        self.direct.notify_surface_teardown();
    }
}

impl HostServiceProvider for WebHostServices {
    fn invoke_raw_with_id(&self, sid: u32, mid: u32, req_id: u64, req: &[u8]) -> Result<InvokeResult, ServiceError> {
        #[cfg(feature = "inspector")]
        if sid == SERVICE_WINDOW && mid == METHOD_WINDOW_SET_INSPECTOR { return self.handle_window_inspector(req); }
        self.registry.invoke_raw_with_id(sid, mid, req_id, req)
    }
    fn invoke_raw_with_id_for_owner(&self, owner: u64, sid: u32, mid: u32, req_id: u64, req: &[u8]) -> Result<InvokeResult, ServiceError> {
        #[cfg(feature = "inspector")]
        if sid == SERVICE_WINDOW && mid == METHOD_WINDOW_SET_INSPECTOR { return self.handle_window_inspector(req); }
        self.registry.invoke_raw_with_id_for_owner(owner, sid, mid, req_id, req)
    }
    fn typed_service(&self, sid: u32, mid: u32, tid: TypeId) -> Option<Arc<dyn Any + Send + Sync>> { self.registry.typed_service(sid, mid, tid) }
    fn channel_publish(&self, cid: u32, retain: bool, payload: &[u8]) -> Result<(), ServiceError> { self.registry.channel_publish(cid, retain, payload) }
    fn poll_host_events(&self) -> Vec<HostEvent> { self.registry.poll_host_events() }
    fn typed_event_bus(&self) -> Option<&TypedEventBus> { self.registry.typed_event_bus() }
    fn host_completion_sink(&self) -> Option<&CompletionSink> { Some(self.registry.completion_sink()) }
    fn take_async_response(&self, req_id: u64) -> Option<Result<Vec<u8>, ServiceError>> { self.registry.take_async_response(req_id) }
    fn cancel_pending(&self) -> usize { self.cancel_pending() }
    fn discard_pending(&self) -> usize { self.direct.cancel_pending() + self.registry.discard_pending() }
    fn discard_pending_for_owner(&self, owner: u64) -> usize { self.registry.discard_pending_for_owner(owner) }
}

pub(crate) struct WebHostBridgeOwner {
    services: Arc<WebHostServices>,
    _bridge: HostCallbackBridge<Arc<WebHostServices>>,
}

impl WebHostBridgeOwner {
    pub(crate) fn new(services: Arc<WebHostServices>, bridge: HostCallbackBridge<Arc<WebHostServices>>) -> Self {
        Self { services, _bridge: bridge }
    }
}

impl OwnedHostBridge for WebHostBridgeOwner {
    fn cancel_before_drop(&mut self) { let _ = self.services.cancel_pending(); self.services.notify_surface_teardown(); }
    fn register_web_systems(&self, backend: &mut nativeview_backend_web::WebBackend) {
        #[cfg(feature = "host-webview")]
        backend.table_registry_mut().register(WebViewWebSystem);
        #[cfg(feature = "host-video")]
        backend.table_registry_mut().register(VideoWebSystem);
        let _ = backend;
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) mod wasm_drain {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::{Rc, Weak};
    use std::sync::Arc;

    use nativeview_abi::{NvHostEventBatchBuilder, SurfaceId};
    use nativeview_backend_web_runtime::{WebAppSession, WebDirectCompletion, WebDirectEvent, WebHostDrainBackend, WebHostDrainGuard};

    use super::WebHostServices;
    use crate::wasm_appearance::{HostThemeOverride, apply_host_theme_override_to_events};
    #[cfg(feature = "inspector")]
    use crate::wasm_shell::{set_inspector_flags_synced, toggle_inspector_synced};

    pub(crate) struct WebShellDrainBackend {
        services: Arc<WebHostServices>,
        theme_override: HostThemeOverride,
        #[cfg(feature = "dev-probes")]
        delivered_theme: super::probe_hooks::DeliveredThemeTracker,
    }

    #[cfg(feature = "dev-probes")]
    impl WebShellDrainBackend {
        pub(crate) fn services(&self) -> &Arc<WebHostServices> { &self.services }
        pub(crate) fn delivered_theme(&self) -> (u32, Option<nativeview_system_env::ThemeSnapshot>) { self.delivered_theme.get() }
    }

    impl WebHostDrainBackend for WebShellDrainBackend {
        fn owner_key(&self) -> usize { Arc::as_ptr(&self.services) as usize }
        fn drain_into_session(&self, session: &mut WebAppSession, batch_builder: &mut NvHostEventBatchBuilder, completions: &mut Vec<WebDirectCompletion>, events: &mut Vec<WebDirectEvent>) -> bool {
            #[cfg(feature = "inspector")]
            if let Some(cmd) = self.services.take_pending_inspector() {
                match cmd {
                    Some(bits) => { let _ = set_inspector_flags_synced(session, nativeview_inspector_web::InspectorFlags::from_bits_truncate(bits)); }
                    None => { let _ = toggle_inspector_synced(session); }
                }
            }
            if let Ok(n) = self.services.completion_sink().drain_batch_into(batch_builder) && n > 0 {
                let _ = session.dispatch_host_events(batch_builder.as_bytes());
            }
            if self.services.drain_direct_into(completions, events) > 0 {
                apply_host_theme_override_to_events(&self.theme_override, events);
                #[cfg(feature = "dev-probes")]
                self.delivered_theme.record(events);
                let _ = session.dispatch_direct_items(completions, events);
            }
            self.services.completion_sink().queued_count() > 0 || self.services.direct_state().has_queued()
        }
        fn install_wakes(&self, schedule: Arc<dyn Fn() + Send + Sync>) {
            self.services.direct_state().set_on_ready(Some(Arc::clone(&schedule)));
            self.services.completion_sink().set_on_ready(Some(Arc::clone(&schedule)));
            #[cfg(feature = "inspector")]
            self.services.set_inspector_wake(Some(schedule));
        }
        fn clear_wakes_and_cancel(&self) {
            self.services.direct_state().set_on_ready(None);
            self.services.completion_sink().set_on_ready(None);
            #[cfg(feature = "inspector")]
            self.services.set_inspector_wake(None);
            #[cfg(feature = "host-app-scene")]
            self.services.app_scene().set_event_sink(None);
            let _ = self.services.cancel_pending();
            self.services.notify_surface_teardown();
        }
    }

    pub(crate) type WebHostRuntimeGuard = WebHostDrainGuard<WebShellDrainBackend>;

    thread_local! {
        static ACTIVE_HOST_GUARDS: RefCell<BTreeMap<SurfaceId, Weak<WebHostRuntimeGuard>>> = const { RefCell::new(BTreeMap::new()) };
    }

    pub(crate) struct SurfaceHostGuard {
        surface_id: SurfaceId,
        guard: Rc<WebHostRuntimeGuard>,
    }

    impl Drop for SurfaceHostGuard {
        fn drop(&mut self) {
            let ptr = Rc::as_ptr(&self.guard);
            ACTIVE_HOST_GUARDS.with(|m| {
                let mut map = m.borrow_mut();
                if map.get(&self.surface_id).is_some_and(|w| w.as_ptr() == ptr) { map.remove(&self.surface_id); }
            });
        }
    }

    pub(crate) fn install_web_host_drain(surface_id: SurfaceId, services: Arc<WebHostServices>, session: Weak<RefCell<WebAppSession>>, theme_override: HostThemeOverride) -> SurfaceHostGuard {
        let guard = Rc::new(WebHostDrainGuard::install(
            Rc::new(WebShellDrainBackend {
                services,
                theme_override,
                #[cfg(feature = "dev-probes")]
                delivered_theme: Default::default(),
            }),
            session,
        ));
        ACTIVE_HOST_GUARDS.with(|m| { m.borrow_mut().insert(surface_id, Rc::downgrade(&guard)); });
        SurfaceHostGuard { surface_id, guard }
    }

    #[cfg(feature = "dev-probes")]
    pub(crate) fn with_active_host_guard<R>(surface_id: SurfaceId, f: impl FnOnce(&WebHostRuntimeGuard) -> R) -> Option<R> {
        let guard = ACTIVE_HOST_GUARDS.with(|m| m.borrow().get(&surface_id).and_then(Weak::upgrade))?;
        Some(f(&guard))
    }
}
