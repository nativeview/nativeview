//! Thin `hosts/web-shell` composition wiring the 9 browser capability modules through
//! Direct-First Hybrid FFI (`NV_IFACE_DIRECT_HOST = 6` + [`ServiceSlots`]) and lean
//! `NV_IFACE_HOST = 5`, backed by [`nativeview_backend_web_runtime`].

use std::any::{Any, TypeId};
use std::sync::{Arc, Mutex};

use nativeview_abi::{METHOD_WINDOW_SET_INSPECTOR, NvDirectEventSink, NvDirectHostEnv, SERVICE_WINDOW, SurfaceId, SurfaceToken};
use nativeview_app_scene::{AppSceneService, box_app_scene_host_ops};
use nativeview_app_scene_web::WebAppScene;
use nativeview_backend_web_runtime::{DirectOpsEntry, OwnedHostBridge, WebDirectCompletion, WebDirectEvent, WebDirectState, lock_unpoisoned, next_web_surface_gen};
use nativeview_camera::CameraService;
use nativeview_camera_web::{WebCamera, WebCameraEvents, subscribe_web_camera, web_camera, web_camera_host_ops};
use nativeview_clipboard::ClipboardService;
use nativeview_clipboard_web::{WebClipboard, web_clipboard, web_clipboard_host_ops};
use nativeview_desktop_menu::{DesktopMenuService, box_desktop_menu_host_ops};
use nativeview_desktop_menu_web::WebDesktopMenu;
use nativeview_haptics::{HapticsService, box_haptics_host_ops};
use nativeview_haptics_web::WebHaptics;
use nativeview_host_services::{CompletionSink, HostCallbackBridge, HostEvent, HostServiceProvider, HostServiceRegistry, InvokeResult, ServiceError, ServiceSlots, TypedEventBus};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
use nativeview_linking::LinkingService;
use nativeview_linking_web::{WebLinking, web_linking_host_ops};
use nativeview_share::ShareService;
use nativeview_share_web::{web_share, web_share_host_ops};
use nativeview_system_env::SystemEnvService;
use nativeview_system_env_web::{WebSystemEnv, web_system_env_host_ops};
use nativeview_video::VideoService;
use nativeview_video_web::{
    VideoWebSystem, WebVideo, WebVideoEvents, subscribe_web_video, web_video, web_video_host_ops,
};
use nativeview_web_auth::WebAuthService;
use nativeview_web_auth_web::{web_web_auth, web_web_auth_host_ops};
use nativeview_webview::WebViewService;
use nativeview_webview_web::{
    WebViewWebSystem, WebWebView, WebWebViewEvents, subscribe_web_web_view, web_web_view,
    web_web_view_host_ops,
};

/// Composite browser host-capability service bound to web-hosted NV apps.
pub struct WebHostServices {
    registry: HostServiceRegistry,
    direct: Arc<WebDirectState>,
    slots: ServiceSlots,
    app_scene: Arc<WebAppScene>,
    camera: Arc<WebCamera>,
    /// This surface's camera events (the page shares one camera host); dropping it unroutes them.
    _camera_events: Option<WebCameraEvents>,
    clipboard: Arc<WebClipboard>,
    system_env: Arc<WebSystemEnv>,
    /// This surface's share of the one browser system-env host's theme / locale events.
    #[cfg(target_arch = "wasm32")]
    _system_env_events: Option<nativeview_hybrid_web::EventSubscription>,
    webview: Arc<WebWebView>,
    _webview_events: Option<WebWebViewEvents>,
    video: Arc<WebVideo>,
    _video_events: Option<WebVideoEvents>,
    pending_inspector: Mutex<Option<Option<u8>>>,
    inspector_wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl WebHostServices {
    pub fn new() -> Arc<Self> {
        Self::new_for_surface(SurfaceToken::new(SurfaceId::ROOT, next_web_surface_gen()))
    }
    pub fn new_for_surface(surface: SurfaceToken) -> Arc<Self> {
        Self::with_components(surface, Arc::new(WebAppScene::new()), web_clipboard(), Arc::new(WebSystemEnv::default()))
    }
    pub fn headless(clipboard: Arc<WebClipboard>, system_env: Arc<WebSystemEnv>) -> Arc<Self> {
        Self::headless_for_surface(SurfaceToken::new(SurfaceId::ROOT, next_web_surface_gen()), clipboard, system_env)
    }
    pub fn headless_for_surface(surface: SurfaceToken, clipboard: Arc<WebClipboard>, system_env: Arc<WebSystemEnv>) -> Arc<Self> {
        Self::with_components(surface, Arc::new(WebAppScene::headless()), clipboard, system_env)
    }

    fn with_components(surface: SurfaceToken, app_scene: Arc<WebAppScene>, clipboard: Arc<WebClipboard>, system_env: Arc<WebSystemEnv>) -> Arc<Self> {
        let camera = web_camera();
        let webview = web_web_view();
        let video = web_video();
        let web_auth = web_web_auth();
        let share = web_share();
        let (linking, haptics, desktop_menu) = (
            Arc::new(WebLinking::default()), Arc::new(WebHaptics::default()), Arc::new(WebDesktopMenu::new()),
        );
        let ops: Vec<Box<dyn DirectOpsEntry>> = vec![
            Box::new(box_app_scene_host_ops(Arc::clone(&app_scene))),
            Box::new(web_camera_host_ops(Arc::clone(&camera))),
            Box::new(web_clipboard_host_ops(Arc::clone(&clipboard))),
            Box::new(web_system_env_host_ops(Arc::clone(&system_env))),
            Box::new(web_linking_host_ops(Arc::clone(&linking))),
            Box::new(web_share_host_ops(Arc::clone(&share))),
            Box::new(box_haptics_host_ops(Arc::clone(&haptics))),
            Box::new(box_desktop_menu_host_ops(Arc::clone(&desktop_menu))),
            Box::new(web_web_view_host_ops(Arc::clone(&webview))),
            Box::new(web_video_host_ops(Arc::clone(&video))),
            Box::new(web_web_auth_host_ops(Arc::clone(&web_auth))),
        ];
        let direct = WebDirectState::new(surface, ops);
        let sink = Some(direct.event_sink());
        app_scene.set_event_sink(sink);
        let surface_tok = direct.direct_env().surface;
        let camera_events = subscribe_web_camera(&camera, direct.event_sink(), surface_tok).ok();
        let webview_events = subscribe_web_web_view(&webview, direct.event_sink(), surface_tok).ok();
        let video_events = subscribe_web_video(&video, direct.event_sink(), surface_tok).ok();
        let slots = ServiceSlots::builder()
            .set_value(AppSceneService::new(Arc::clone(&app_scene)))
            .set_value(CameraService::new(Arc::clone(&camera)))
            .set_value(ClipboardService::new(Arc::clone(&clipboard)))
            .set_value(SystemEnvService::new(Arc::clone(&system_env)))
            .set_value(LinkingService::new(linking))
            .set::<ShareService>(Arc::new(ShareService::new(share)))
            .set::<HapticsService>(Arc::new(HapticsService::new(haptics)))
            .set::<DesktopMenuService>(Arc::new(DesktopMenuService::new(desktop_menu)))
            .set::<WebViewService>(Arc::new(WebViewService::new(Arc::clone(&webview))))
            .set::<VideoService>(Arc::new(VideoService::new(Arc::clone(&video))))
            .set::<WebAuthService>(Arc::new(WebAuthService::new(web_auth)))
            .build();
        // Eager: the host's media-query / DPR / font / language watchers run from now on.
        #[cfg(target_arch = "wasm32")]
        let _system_env_events = nativeview_system_env_web::WebSystemEnvHost::subscribe(direct.event_sink(), surface).ok();
        Arc::new(Self {
            registry: HostServiceRegistry::new(), direct, slots, app_scene, camera, _camera_events: camera_events, clipboard, system_env,
            #[cfg(target_arch = "wasm32")]
            _system_env_events,
            webview, _webview_events: webview_events, video, _video_events: video_events, pending_inspector: Mutex::new(None), inspector_wake: Mutex::new(None),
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
    pub fn app_scene(&self) -> &Arc<WebAppScene> { &self.app_scene }
    pub fn camera(&self) -> &Arc<WebCamera> { &self.camera }
    pub fn clipboard(&self) -> &Arc<WebClipboard> { &self.clipboard }
    pub fn system_env(&self) -> &Arc<WebSystemEnv> { &self.system_env }
    pub fn webview(&self) -> &Arc<WebWebView> { &self.webview }
    pub fn video(&self) -> &Arc<WebVideo> { &self.video }
    pub fn completion_sink(&self) -> &CompletionSink { self.registry.completion_sink() }
    pub fn cancel_pending(&self) -> usize { self.direct.cancel_pending() + self.registry.cancel_pending() }
    pub fn notify_surface_teardown(&self) { self.direct.notify_surface_teardown(); }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn set_inspector_wake(&self, wake: Option<Arc<dyn Fn() + Send + Sync>>) { *lock_unpoisoned(&self.inspector_wake) = wake; }
    pub fn take_pending_inspector(&self) -> Option<Option<u8>> { lock_unpoisoned(&self.pending_inspector).take() }

    fn handle_window_inspector(&self, request: &[u8]) -> Result<InvokeResult, ServiceError> {
        if request.len() > 1 { return Err(ServiceError::InvalidArg("METHOD_WINDOW_SET_INSPECTOR expects 0 or 1 byte".to_owned())); }
        *lock_unpoisoned(&self.pending_inspector) = Some(request.first().copied());
        if let Some(cb) = lock_unpoisoned(&self.inspector_wake).clone() { cb(); }
        Ok(InvokeResult::Ready(Vec::new().into()))
    }
}

impl Drop for WebHostServices {
    fn drop(&mut self) {
        self.app_scene.set_event_sink(None);
        self.direct.notify_surface_teardown();
    }
}

impl HostServiceProvider for WebHostServices {
    fn invoke_raw_with_id(&self, sid: u32, mid: u32, req_id: u64, req: &[u8]) -> Result<InvokeResult, ServiceError> {
        if sid == SERVICE_WINDOW && mid == METHOD_WINDOW_SET_INSPECTOR { return self.handle_window_inspector(req); }
        self.registry.invoke_raw_with_id(sid, mid, req_id, req)
    }
    fn invoke_raw_with_id_for_owner(&self, owner: u64, sid: u32, mid: u32, req_id: u64, req: &[u8]) -> Result<InvokeResult, ServiceError> {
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
        backend.table_registry_mut().register(WebViewWebSystem);
        backend.table_registry_mut().register(VideoWebSystem);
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
    use crate::wasm_shell::{set_inspector_flags_synced, toggle_inspector_synced};

    pub(crate) struct WebShellDrainBackend {
        services: Arc<WebHostServices>,
        theme_override: HostThemeOverride,
        /// `(theme_changed events delivered, the last one)` to this surface's session.
        #[cfg(feature = "dev-probes")]
        delivered_theme: std::cell::Cell<(u32, Option<nativeview_system_env::ThemeSnapshot>)>,
    }

    #[cfg(feature = "dev-probes")]
    impl WebShellDrainBackend {
        pub(crate) fn services(&self) -> &Arc<WebHostServices> { &self.services }
        pub(crate) fn delivered_theme(&self) -> (u32, Option<nativeview_system_env::ThemeSnapshot>) { self.delivered_theme.get() }
        fn record_delivered_theme(&self, evs: &[WebDirectEvent]) {
            for ev in evs.iter().filter(|ev| ev.service_id == nativeview_system_env::NV_MOD_SYSTEM_ENV_SERVICE_ID && ev.event_id == nativeview_system_env::EVENT_THEME_CHANGED) {
                let (n, _) = self.delivered_theme.get();
                self.delivered_theme.set((n + 1, nativeview_system_env::ThemeSnapshot::from_repr_c_bytes(&ev.payload).ok()));
            }
        }
    }

    impl WebHostDrainBackend for WebShellDrainBackend {
        fn owner_key(&self) -> usize { Arc::as_ptr(&self.services) as usize }
        fn drain_into_session(&self, session: &mut WebAppSession, batch_builder: &mut NvHostEventBatchBuilder, completions: &mut Vec<WebDirectCompletion>, events: &mut Vec<WebDirectEvent>) -> bool {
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
                self.record_delivered_theme(events);
                let _ = session.dispatch_direct_items(completions, events);
            }
            self.services.completion_sink().queued_count() > 0 || self.services.direct_state().has_queued()
        }
        fn install_wakes(&self, schedule: Arc<dyn Fn() + Send + Sync>) {
            self.services.direct_state().set_on_ready(Some(Arc::clone(&schedule)));
            self.services.completion_sink().set_on_ready(Some(Arc::clone(&schedule)));
            self.services.set_inspector_wake(Some(schedule));
        }
        fn clear_wakes_and_cancel(&self) {
            self.services.direct_state().set_on_ready(None);
            self.services.completion_sink().set_on_ready(None);
            self.services.set_inspector_wake(None);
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
                delivered_theme: std::cell::Cell::new((0, None)),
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
