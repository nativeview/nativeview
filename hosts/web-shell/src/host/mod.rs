//! Thin `hosts/web-shell` composition wiring the 9 browser capability modules through
//! Direct-First Hybrid FFI (`NV_IFACE_DIRECT_HOST = 6` + [`ServiceSlots`]) and lean
//! `NV_IFACE_HOST = 5`, backed by [`nativeview_backend_web_runtime`].

use std::any::{Any, TypeId};
use std::sync::{Arc, Mutex};

use nativeview_abi::{METHOD_WINDOW_SET_INSPECTOR, NvDirectEventSink, NvDirectHostEnv, SERVICE_WINDOW, SurfaceId, SurfaceToken};
use nativeview_app_scene::{AppSceneBackend, box_app_scene_backend_host_ops};
use nativeview_app_scene_web::WebAppScene;
use nativeview_backend_web_runtime::{DirectOpsEntry, OwnedHostBridge, WebDirectCompletion, WebDirectEvent, WebDirectState, lock_unpoisoned, next_web_surface_gen};
use nativeview_camera::{CameraBackend, box_camera_host_ops};
use nativeview_camera_web::WebCamera;
use nativeview_clipboard::ClipboardBackend;
use nativeview_clipboard_web::{WebClipboard, web_clipboard, web_clipboard_host_ops};
use nativeview_desktop_menu::{DesktopMenuBackend, box_desktop_menu_backend_host_ops};
use nativeview_desktop_menu_web::WebDesktopMenu;
use nativeview_haptics::{HapticsBackend, box_haptics_host_ops};
use nativeview_haptics_web::WebHaptics;
use nativeview_host_services::{CompletionSink, HostCallbackBridge, HostEvent, HostServiceProvider, HostServiceRegistry, InvokeResult, ServiceError, ServiceSlots, TypedEventBus};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
use nativeview_linking::LinkingBackend;
use nativeview_linking_web::{WebLinking, web_linking_host_ops};
use nativeview_system_env::{SystemEnvBackend, box_system_env_backend_host_ops};
use nativeview_system_env_web::{WebSystemEnv, WebThemeWatcher};
use nativeview_video::{VideoBackend, box_video_host_ops};
use nativeview_video_web::WebVideo;
use nativeview_webview::{WebViewBackend, box_web_view_host_ops};
use nativeview_webview_web::WebWebView;

/// Composite browser host-capability service bound to web-hosted NV apps.
pub struct WebHostServices {
    registry: HostServiceRegistry,
    direct: Arc<WebDirectState>,
    slots: ServiceSlots,
    app_scene: Arc<WebAppScene>,
    camera: Arc<WebCamera>,
    clipboard: Arc<WebClipboard>,
    system_env: Arc<WebSystemEnv>,
    webview: Arc<WebWebView>,
    video: Arc<WebVideo>,
    pending_inspector: Mutex<Option<Option<u8>>>,
    inspector_wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl WebHostServices {
    pub fn new() -> Arc<Self> {
        Self::new_for_surface(SurfaceToken::new(SurfaceId::ROOT, next_web_surface_gen()))
    }
    pub fn new_for_surface(surface: SurfaceToken) -> Arc<Self> {
        Self::with_components(surface, Arc::new(WebAppScene::new()), Arc::new(WebCamera::new()), web_clipboard(), Arc::new(WebSystemEnv::new()))
    }
    pub fn headless(clipboard: Arc<WebClipboard>, system_env: Arc<WebSystemEnv>) -> Arc<Self> {
        Self::headless_for_surface(SurfaceToken::new(SurfaceId::ROOT, next_web_surface_gen()), clipboard, system_env)
    }
    pub fn headless_for_surface(surface: SurfaceToken, clipboard: Arc<WebClipboard>, system_env: Arc<WebSystemEnv>) -> Arc<Self> {
        Self::with_components(surface, Arc::new(WebAppScene::headless()), Arc::new(WebCamera::headless()), clipboard, system_env)
    }

    fn with_components(surface: SurfaceToken, app_scene: Arc<WebAppScene>, camera: Arc<WebCamera>, clipboard: Arc<WebClipboard>, system_env: Arc<WebSystemEnv>) -> Arc<Self> {
        let (linking, haptics, desktop_menu, webview, video) = (
            Arc::new(WebLinking::default()), Arc::new(WebHaptics::default()), Arc::new(WebDesktopMenu::new()),
            Arc::new(WebWebView::new()), Arc::new(WebVideo::new()),
        );
        let ops: Vec<Box<dyn DirectOpsEntry>> = vec![
            Box::new(box_app_scene_backend_host_ops(Arc::clone(&app_scene))),
            Box::new(box_camera_host_ops(Arc::clone(&camera))),
            Box::new(web_clipboard_host_ops(Arc::clone(&clipboard))),
            Box::new(box_system_env_backend_host_ops(Arc::clone(&system_env))),
            Box::new(web_linking_host_ops(Arc::clone(&linking))),
            Box::new(box_haptics_host_ops(Arc::clone(&haptics))),
            Box::new(box_desktop_menu_backend_host_ops(Arc::clone(&desktop_menu))),
            Box::new(box_web_view_host_ops(Arc::clone(&webview))),
            Box::new(box_video_host_ops(Arc::clone(&video))),
        ];
        let direct = WebDirectState::new(surface, ops);
        // A recreated runtime gets a fresh linking host that replays the page's launch URL once.
        #[cfg(target_arch = "wasm32")]
        let _ = WebLinking::install(direct.event_sink());
        let sink = Some(direct.event_sink());
        app_scene.set_event_sink(sink);
        camera.set_event_sink(sink);
        webview.set_event_sink(sink);
        video.set_event_sink(sink);
        let slots = ServiceSlots::builder()
            .set::<dyn AppSceneBackend>(Arc::clone(&app_scene) as Arc<dyn AppSceneBackend>)
            .set::<dyn CameraBackend>(Arc::clone(&camera) as Arc<dyn CameraBackend>)
            .set::<dyn ClipboardBackend>(Arc::clone(&clipboard) as Arc<dyn ClipboardBackend>)
            .set::<dyn SystemEnvBackend>(Arc::clone(&system_env) as Arc<dyn SystemEnvBackend>)
            .set::<dyn LinkingBackend>(linking as Arc<dyn LinkingBackend>)
            .set::<dyn HapticsBackend>(haptics as Arc<dyn HapticsBackend>)
            .set::<dyn DesktopMenuBackend>(desktop_menu as Arc<dyn DesktopMenuBackend>)
            .set::<dyn WebViewBackend>(Arc::clone(&webview) as Arc<dyn WebViewBackend>)
            .set::<dyn VideoBackend>(Arc::clone(&video) as Arc<dyn VideoBackend>)
            .build();
        Arc::new(Self {
            registry: HostServiceRegistry::new(), direct, slots, app_scene, camera, clipboard,
            system_env, webview, video, pending_inspector: Mutex::new(None), inspector_wake: Mutex::new(None),
        })
    }

    pub fn into_bridge(self: &Arc<Self>) -> HostCallbackBridge<Arc<Self>> { HostCallbackBridge::new(Arc::clone(self)) }
    pub fn direct_env(&self) -> NvDirectHostEnv { self.direct.direct_env() }
    pub fn direct_event_sink(&self) -> NvDirectEventSink { self.direct.event_sink() }
    pub fn service_slots(&self) -> &ServiceSlots { &self.slots }
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn direct_state(&self) -> &Arc<WebDirectState> { &self.direct }
    pub(crate) fn drain_direct_into(&self, comps: &mut Vec<WebDirectCompletion>, evs: &mut Vec<WebDirectEvent>) -> usize {
        WebCamera::reap_settled_closures();
        self.direct.drain_into(comps, evs)
    }
    pub fn app_scene(&self) -> &Arc<WebAppScene> { &self.app_scene }
    pub fn camera(&self) -> &Arc<WebCamera> { &self.camera }
    pub fn clipboard(&self) -> &Arc<WebClipboard> { &self.clipboard }
    pub fn system_env(&self) -> &Arc<WebSystemEnv> { &self.system_env }
    pub fn webview(&self) -> &Arc<WebWebView> { &self.webview }
    pub fn video(&self) -> &Arc<WebVideo> { &self.video }
    pub fn completion_sink(&self) -> &CompletionSink { self.registry.completion_sink() }
    pub fn install_theme_watcher(&self) -> WebThemeWatcher { WebThemeWatcher::install(Arc::clone(&self.system_env), self.direct.event_sink()) }
    pub fn cancel_pending(&self) -> usize {
        let n = self.direct.cancel_pending() + self.registry.cancel_pending();
        self.camera.cancel_pending();
        n
    }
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
        self.camera.set_event_sink(None);
        self.camera.cancel_pending();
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
    fn discard_pending(&self) -> usize {
        let n = self.direct.cancel_pending() + self.registry.discard_pending();
        self.camera.cancel_pending();
        n
    }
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
        backend.table_registry_mut().register(self.services.webview().table_system());
        backend.table_registry_mut().register(self.services.video().table_system());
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
    use nativeview_system_env_web::WebThemeWatcher;

    use super::WebHostServices;
    use crate::wasm_appearance::{HostThemeOverride, apply_host_theme_override_to_events};
    use crate::wasm_shell::{set_inspector_flags_synced, toggle_inspector_synced};

    pub(crate) struct WebShellDrainBackend {
        services: Arc<WebHostServices>,
        _theme_watcher: WebThemeWatcher,
        theme_override: HostThemeOverride,
    }

    #[cfg(feature = "dev-probes")]
    impl WebShellDrainBackend {
        pub(crate) fn services(&self) -> &Arc<WebHostServices> { &self.services }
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
                apply_host_theme_override_to_events(&self.services, &self.theme_override, events);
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
        let theme_watcher = services.install_theme_watcher();
        let guard = Rc::new(WebHostDrainGuard::install(
            Rc::new(WebShellDrainBackend { services, _theme_watcher: theme_watcher, theme_override }),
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
