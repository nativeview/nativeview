//! Browser `wasm32` `#[wasm_bindgen]` surface controller ([`WebAppController`]) and app
//! boot/hydration/SSR entrypoints delegating lifecycle orchestration to [`nativeview_backend_web_runtime`].

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::SurfaceId;
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::{MountHook, MountMode, SsrRenderResult, SurfaceRuntimeHooks, WebAppSession, WebSurfaceController, active_shell_count_raw, active_surface_ids_raw, start_surface_app_with_mode};
#[cfg(any(feature = "app-studio", feature = "app-kitchen-sink"))]
use nativeview_backend_web_runtime::DEFAULT_SURFACE_ID;
use nativeview_engine::Viewport;
#[cfg(feature = "app-kitchen-sink")]
use nativeview_example_kitchen_sink_app::tv_web::{KitchenSinkTvHandle, KitchenSinkTvHost};
use nativeview_inspector_web::{InspectorFlags, WebBackendInspectorExt};
#[cfg(any(feature = "app-studio", feature = "app-kitchen-sink"))]
use nativeview_island_web::IslandMountHandle;
use wasm_bindgen::prelude::*;

#[cfg(any(feature = "app-studio", feature = "app-kitchen-sink", feature = "web-host-services"))]
use crate::app_sessions::WebAppSessionExt;
#[cfg(feature = "web-host-services")]
use crate::host_services::{WebHostServices, wasm_drain::{SurfaceHostGuard, install_web_host_drain}};
use crate::wasm_appearance::{HostThemeOverride, dispatch_appearance, live_theme, subscribe_host_theme_channel};
#[cfg(not(feature = "web-host-services"))]
use crate::wasm_appearance::install_standalone_theme_watcher;

pub(crate) fn set_inspector_flags_synced(session: &mut WebAppSession, flags: InspectorFlags) -> InspectorFlags {
    let ptr: *const nativeview_store::NodeStore = session.store();
    // SAFETY: `ptr` references `session.app`'s store while `backend_mut()` mutates disjoint `session.backend`.
    session.backend_mut().set_inspector_flags_with_store(unsafe { &*ptr }, flags);
    session.backend().inspector_flags()
}

pub(crate) fn toggle_inspector_synced(session: &mut WebAppSession) -> InspectorFlags {
    let ptr: *const nativeview_store::NodeStore = session.store();
    // SAFETY: `ptr` references `session.app`'s store while `backend_mut()` mutates disjoint `session.backend`.
    session.backend_mut().toggle_inspector_with_store(unsafe { &*ptr })
}

fn install_inspector_hooks(window: &web_sys::Window, mount_root: &web_sys::Element, session: &Rc<RefCell<WebAppSession>>, suspended: Rc<Cell<bool>>) -> Option<nativeview_inspector_web::InspectorShortcutGuard> {
    let (weak_close, owner_key) = (Rc::downgrade(session), Rc::as_ptr(session) as usize);
    session.borrow_mut().backend_mut().set_inspector_on_close(Some(Rc::new(move || {
        let weak = weak_close.clone();
        nativeview_backend_web::microtask::enqueue_microtask(owner_key, move || {
            if let Some(s) = weak.upgrade() && let Ok(mut g) = s.try_borrow_mut() && g.backend().inspector_flags().is_empty() {
                set_inspector_flags_synced(&mut g, InspectorFlags::NONE);
            }
        });
    })));
    let weak_key = Rc::downgrade(session);
    nativeview_inspector_web::install_inspector_shortcut(window, mount_root, suspended, move || {
        weak_key.upgrade().is_some_and(|s| s.try_borrow_mut().is_ok_and(|mut g| { let _ = toggle_inspector_synced(&mut g); true }))
    })
}

#[wasm_bindgen]
pub fn active_surface_ids() -> Vec<u32> { active_surface_ids_raw() }

#[wasm_bindgen]
pub fn active_shell_count() -> usize { active_shell_count_raw() }

/// Browser `wasm_bindgen` controller handle for one mounted `nativeview-web-shell` surface.
#[wasm_bindgen]
pub struct WebAppController {
    inner: WebSurfaceController,
    #[cfg(feature = "app-kitchen-sink")]
    tv: Option<KitchenSinkTvHandle>,
}

#[cfg(any(feature = "app-studio", feature = "app-kitchen-sink"))]
impl IslandMountHandle for WebAppController {
    fn set_suspended(&self, paused: bool) { self.inner.set_suspended(paused); }
    fn clear_snapshot(&self) { self.inner.clear_snapshot(); }
    fn unmount(&self) { self.inner.unmount(); }
    fn is_hydrated(&self) -> bool { self.inner.is_hydrated() }
    fn hydration_mismatch_count(&self) -> usize { self.inner.hydration_mismatch_count() }
}

#[wasm_bindgen]
impl WebAppController {
    #[wasm_bindgen(getter)]
    pub fn app_name(&self) -> String { self.inner.app_name() }
    #[wasm_bindgen(getter)]
    pub fn mount_id(&self) -> String { self.inner.mount_id() }
    #[wasm_bindgen(getter)]
    pub fn surface_id(&self) -> u32 { self.inner.surface_id() }
    pub fn node_count(&self) -> usize { self.inner.node_count() }
    pub fn render_html(&self) -> String { self.inner.render_html() }
    pub fn render_ssr_bundle(&self) -> SsrRenderResult { self.inner.render_ssr_bundle() }
    pub fn is_hydrated(&self) -> bool { self.inner.is_hydrated() }
    pub fn hydration_mismatch_count(&self) -> usize { self.inner.hydration_mismatch_count() }
    pub fn hydration_mismatch_details(&self) -> String { self.inner.hydration_mismatch_details() }
    pub fn hydration_adopted_count(&self) -> usize { self.inner.hydration_adopted_count() }
    pub fn hydration_replaced_count(&self) -> usize { self.inner.hydration_replaced_count() }
    pub fn hydration_seeded_rules(&self) -> usize { self.inner.hydration_seeded_rules() }
    pub fn stylesheet_rule_count(&self) -> usize { self.inner.stylesheet_rule_count() }
    pub fn hydration_replayed_events(&self) -> usize { self.inner.hydration_replayed_events() }
    pub fn hydration_reconciled_dirty_controls(&self) -> usize { self.inner.hydration_reconciled_dirty_controls() }
    pub fn restored_from_snapshot(&self) -> bool { self.inner.restored_from_snapshot() }
    pub fn save_snapshot_now(&self) -> bool { self.inner.save_snapshot_now() }
    pub fn clear_snapshot(&self) { self.inner.clear_snapshot(); }
    pub fn keyboard_inset_height(&self) -> f32 { self.inner.keyboard_inset_height() }
    pub fn keyboard_visible(&self) -> bool { self.inner.keyboard_visible() }
    pub fn dispatch_viewport_resize(&self, w: f32, h: f32) -> Result<bool, JsValue> { self.inner.dispatch_viewport_resize(w, h) }
    pub fn dispatch_keydown(&self, key: &str, meta: bool, ctrl: bool) -> Result<bool, JsValue> { self.inner.dispatch_keydown(key, meta, ctrl) }
    pub fn set_suspended(&self, paused: bool) { self.inner.set_suspended(paused); }
    pub fn unmount(&self) { self.inner.unmount(); }
    pub fn read_dropped_file(&self, handle_id: u64) -> Result<js_sys::Promise, JsValue> { self.inner.read_dropped_file(handle_id) }
    pub fn dropped_file_count(&self) -> usize { self.inner.dropped_file_count() }
    pub fn has_drag_source_listeners(&self) -> bool { self.inner.has_drag_source_listeners() }
    pub fn has_drop_target_listeners(&self) -> bool { self.inner.has_drop_target_listeners() }
    pub fn has_any_drag_listeners(&self) -> bool { self.inner.has_any_drag_listeners() }
    pub fn inspector_flags(&self) -> u8 { self.inner.session().borrow().backend().inspector_flags().bits() }
    pub fn set_inspector_flags(&self, flags: u8) -> u8 {
        set_inspector_flags_synced(&mut self.inner.session().borrow_mut(), InspectorFlags::from_bits_truncate(flags)).bits()
    }
    pub fn toggle_inspector(&self) -> u8 { toggle_inspector_synced(&mut self.inner.session().borrow_mut()).bits() }
    #[cfg(feature = "dev")]
    pub fn debug_set_inspector_flags_no_store(&self, flags: u8) -> u8 {
        let mut s = self.inner.session().borrow_mut();
        s.backend_mut().set_inspector_flags(InspectorFlags::from_bits_truncate(flags));
        s.backend().inspector_flags().bits()
    }
    #[cfg(feature = "app-kitchen-sink")]
    pub fn set_tv_mode(&self, enabled: bool) -> bool { self.tv.as_ref().is_some_and(|tv| tv.set_enabled(enabled)) }
    #[cfg(feature = "app-kitchen-sink")]
    pub fn tv_mode_enabled(&self) -> bool { self.tv.as_ref().is_some_and(KitchenSinkTvHandle::is_enabled) }
    #[cfg(feature = "app-kitchen-sink")]
    pub fn tv_platform(&self) -> String { self.tv.as_ref().map_or_else(|| "Standard".to_owned(), KitchenSinkTvHandle::platform_name) }
    #[cfg(feature = "app-kitchen-sink")]
    pub fn tv_last_action(&self) -> String { self.tv.as_ref().map_or_else(String::new, KitchenSinkTvHandle::last_action) }
    #[cfg(feature = "app-kitchen-sink")]
    pub fn tv_action_log(&self) -> String { self.tv.as_ref().map_or_else(String::new, KitchenSinkTvHandle::action_log) }
    #[cfg(feature = "app-kitchen-sink")]
    pub fn tv_clear_action_log(&self) { if let Some(tv) = self.tv.as_ref() { tv.clear_action_log(); } }
    #[cfg(feature = "app-kitchen-sink")]
    pub fn tv_controller_released(&self) -> bool { self.tv.as_ref().is_none_or(KitchenSinkTvHandle::controller_released) }
}

#[cfg(feature = "app-kitchen-sink")]
struct SessionTvHost {
    session: std::rc::Weak<RefCell<WebAppSession>>,
    trigger: Option<nativeview_backend_web_runtime::SnapshotTrigger>,
}

#[cfg(feature = "app-kitchen-sink")]
impl KitchenSinkTvHost for SessionTvHost {
    fn try_with_backend(&self, f: &mut dyn FnMut(&mut WebBackend)) -> bool {
        let Some(s) = self.session.upgrade() else { return false };
        let Ok(mut g) = s.try_borrow_mut() else { return false };
        f(g.backend_mut());
        true
    }
    fn mutate_state(&self, f: &mut dyn FnMut(&mut nativeview_example_kitchen_sink_app::KitchenSinkState) -> bool) -> bool {
        let Some(s) = self.session.upgrade() else { return false };
        let Ok(mut g) = s.try_borrow_mut() else { return false };
        match g.update_kitchen_sink_state(f) {
            Ok(true) => { if let Some(t) = self.trigger.as_ref() { t.schedule_debounced(); } true }
            Ok(false) => false,
            Err(err) => { web_sys::console::error_1(&JsValue::from_str(&format!("[NV Web TV] {err}"))); false }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn start_shell_surface<F>(
    app_name: &'static str,
    surface_id: SurfaceId,
    mount_id: &str,
    ws_url: Option<String>,
    hydrate: bool,
    mode: MountMode,
    build_session: F,
    mount_hook: Option<MountHook>,
) -> Result<WebAppController, JsValue>
where
    F: FnOnce(SurfaceId, WebBackend, Viewport) -> WebAppSession,
{
    let host_theme_override: HostThemeOverride = Rc::new(Cell::new(None));
    #[cfg(feature = "web-host-services")]
    let web_host = WebHostServices::new_for_surface(nativeview_abi::SurfaceToken::new(surface_id, nativeview_backend_web_runtime::next_web_surface_gen()));
    #[cfg(feature = "web-host-services")]
    let system_env = std::sync::Arc::clone(web_host.system_env());
    #[cfg(not(feature = "web-host-services"))]
    let system_env = std::sync::Arc::new(nativeview_system_env_web::WebSystemEnv::default());
    #[cfg(feature = "web-host-services")]
    let host_guard_slot: Rc<RefCell<Option<SurfaceHostGuard>>> = Rc::default();
    #[cfg(feature = "app-kitchen-sink")]
    let tv_slot: Rc<RefCell<Option<KitchenSinkTvHandle>>> = Rc::default();

    #[cfg(feature = "web-host-services")]
    let web_host_pre = std::sync::Arc::clone(&web_host);
    let on_pre_boot_session = Box::new(move |session: &mut WebAppSession, should_hydrate: bool| {
        session.set_on_unbind(Some(Box::new(|b: &mut WebBackend| b.set_inspector_flags(InspectorFlags::NONE))));
        #[cfg(feature = "web-host-services")]
        if !should_hydrate { session.bind_web_host_services(std::sync::Arc::clone(&web_host_pre)); }
        #[cfg(not(feature = "web-host-services"))]
        let _ = should_hydrate;
    });

    #[cfg(feature = "web-host-services")]
    let (wh_m, g_m, th_m) = (std::sync::Arc::clone(&web_host), Rc::clone(&host_guard_slot), Rc::clone(&host_theme_override));
    let on_mounted: MountHook = Box::new(move |mounted| {
        #[cfg(feature = "web-host-services")]
        { *g_m.borrow_mut() = Some(install_web_host_drain(surface_id, std::sync::Arc::clone(&wh_m), Rc::downgrade(mounted.session()), Rc::clone(&th_m))); }
        if let Some(hook) = mount_hook { hook(mounted); }
    });

    #[cfg(feature = "web-host-services")]
    let wh_b = std::sync::Arc::clone(&web_host);
    let env_boot = std::sync::Arc::clone(&system_env);
    let on_boot_ready = Box::new(move |guard: &mut WebAppSession, _window: &web_sys::Window, should_hydrate: bool| {
        #[cfg(feature = "web-host-services")]
        if should_hydrate && guard.bind_web_host_services(std::sync::Arc::clone(&wh_b)) {
            guard.render_initial().map_err(|e| JsValue::from_str(&format!("post-hydration host render failed: {e}")))?;
        }
        #[cfg(not(feature = "web-host-services"))]
        let _ = should_hydrate;
        dispatch_appearance(guard, live_theme(&env_boot));
        Ok(())
    });

    #[cfg(feature = "app-kitchen-sink")]
    let tv_slot_attach = Rc::clone(&tv_slot);
    let on_attach_guards = Box::new(move |window: &web_sys::Window, container: &web_sys::Element, session: &Rc<RefCell<WebAppSession>>, suspended: Rc<Cell<bool>>, trigger: Option<nativeview_backend_web_runtime::SnapshotTrigger>| {
        let mut guards: Vec<Box<dyn Any>> = Vec::new();
        if let Some(g) = install_inspector_hooks(window, container, session, suspended) { guards.push(Box::new(g)); }
        if let Some(sub) = subscribe_host_theme_channel(window, Rc::downgrade(session), Rc::clone(&host_theme_override), std::sync::Arc::clone(&system_env)) {
            guards.push(Box::new(sub));
        }
        #[cfg(not(feature = "web-host-services"))]
        guards.push(Box::new(install_standalone_theme_watcher(Rc::downgrade(session), Rc::clone(&host_theme_override))));
        #[cfg(feature = "web-host-services")]
        if let Some(g) = host_guard_slot.borrow_mut().take() { guards.push(Box::new(g)); }
        #[cfg(feature = "app-kitchen-sink")]
        let on_teardown: Option<Box<dyn FnOnce()>> = {
            let is_kitchen_sink = session.borrow().app_slug() == Some("kitchen-sink");
            is_kitchen_sink.then(|| {
                let tv = KitchenSinkTvHandle::attach(window, container, Rc::new(SessionTvHost { session: Rc::downgrade(session), trigger }));
                *tv_slot_attach.borrow_mut() = Some(tv.clone());
                Box::new(move || tv.teardown()) as Box<dyn FnOnce()>
            })
        };
        #[cfg(not(feature = "app-kitchen-sink"))]
        let on_teardown: Option<Box<dyn FnOnce()>> = { let _ = trigger; None };
        (guards, on_teardown)
    });

    let inner = start_surface_app_with_mode(
        app_name, surface_id, mount_id, ws_url, hydrate, mode, build_session,
        SurfaceRuntimeHooks {
            on_pre_boot_session: Some(on_pre_boot_session), on_mounted: Some(on_mounted),
            on_boot_ready: Some(on_boot_ready), on_attach_guards: Some(on_attach_guards),
        },
    )?;
    Ok(WebAppController { inner, #[cfg(feature = "app-kitchen-sink")] tv: tv_slot.borrow_mut().take() })
}

#[cfg(any(feature = "app-studio", feature = "app-kitchen-sink"))]
fn parse_surface_id(surface_id: u32) -> Result<SurfaceId, JsValue> {
    SurfaceId::from_raw(surface_id).ok_or_else(|| JsValue::from_str("surface_id must have a non-zero 24-bit index"))
}

#[cfg(feature = "app-studio")]
#[wasm_bindgen]
pub fn start_studio_workspace_app(mount_id: &str, ws_url: Option<String>) -> Result<WebAppController, JsValue> {
    start_studio_workspace_app_on_surface(DEFAULT_SURFACE_ID.raw(), mount_id, ws_url)
}
#[cfg(feature = "app-studio")]
#[wasm_bindgen]
pub fn start_studio_workspace_app_on_surface(sid: u32, mount_id: &str, ws_url: Option<String>) -> Result<WebAppController, JsValue> {
    start_shell_surface("StudioWorkspaceApp", parse_surface_id(sid)?, mount_id, ws_url, false, MountMode::Standalone, WebAppSession::new_studio_workspace, None)
}
#[cfg(feature = "app-studio")]
#[wasm_bindgen]
pub fn hydrate_studio_workspace_app(mount_id: &str, ws_url: Option<String>) -> Result<WebAppController, JsValue> {
    hydrate_studio_workspace_app_on_surface(DEFAULT_SURFACE_ID.raw(), mount_id, ws_url)
}
#[cfg(feature = "app-studio")]
#[wasm_bindgen]
pub fn hydrate_studio_workspace_app_on_surface(sid: u32, mount_id: &str, ws_url: Option<String>) -> Result<WebAppController, JsValue> {
    start_shell_surface("StudioWorkspaceApp", parse_surface_id(sid)?, mount_id, ws_url, true, MountMode::Standalone, WebAppSession::new_studio_workspace, None)
}
#[cfg(feature = "app-studio")]
#[wasm_bindgen]
pub fn render_studio_ssr_bundle() -> Result<SsrRenderResult, JsValue> {
    let mut s = WebAppSession::new_studio_workspace(DEFAULT_SURFACE_ID, WebBackend::new(), Viewport { width: 1280.0, height: 800.0, scale_factor: 1.0 });
    s.render_initial().map_err(|e| JsValue::from_str(&format!("studio SSR render failed: {e}")))?;
    Ok(SsrRenderResult::from_output(s.render_ssr()))
}
#[cfg(feature = "app-studio")]
#[wasm_bindgen]
pub fn render_studio_ssr_document(title: &str) -> Result<String, JsValue> {
    let mut s = WebAppSession::new_studio_workspace(DEFAULT_SURFACE_ID, WebBackend::new(), Viewport { width: 1280.0, height: 800.0, scale_factor: 1.0 });
    s.render_initial().map_err(|e| JsValue::from_str(&format!("studio SSR document render failed: {e}")))?;
    Ok(s.render_ssr_document(&nativeview_backend_web::SsrDocumentOptions { title: title.to_owned(), ..Default::default() }))
}
#[cfg(feature = "app-kitchen-sink")]
#[wasm_bindgen]
pub fn start_kitchen_sink_app(mount_id: &str, ws_url: Option<String>) -> Result<WebAppController, JsValue> {
    start_kitchen_sink_app_on_surface(DEFAULT_SURFACE_ID.raw(), mount_id, ws_url)
}
#[cfg(feature = "app-kitchen-sink")]
#[wasm_bindgen]
pub fn start_kitchen_sink_app_on_surface(sid: u32, mount_id: &str, ws_url: Option<String>) -> Result<WebAppController, JsValue> {
    start_shell_surface("KitchenSinkApp", parse_surface_id(sid)?, mount_id, ws_url, false, MountMode::Standalone, WebAppSession::new_kitchen_sink, None)
}
#[cfg(feature = "app-kitchen-sink")]
#[wasm_bindgen]
pub fn hydrate_kitchen_sink_app(mount_id: &str, ws_url: Option<String>) -> Result<WebAppController, JsValue> {
    hydrate_kitchen_sink_app_on_surface(DEFAULT_SURFACE_ID.raw(), mount_id, ws_url)
}
#[cfg(feature = "app-kitchen-sink")]
#[wasm_bindgen]
pub fn hydrate_kitchen_sink_app_on_surface(sid: u32, mount_id: &str, ws_url: Option<String>) -> Result<WebAppController, JsValue> {
    start_shell_surface("KitchenSinkApp", parse_surface_id(sid)?, mount_id, ws_url, true, MountMode::Standalone, WebAppSession::new_kitchen_sink, None)
}
#[cfg(feature = "app-kitchen-sink")]
#[wasm_bindgen]
pub fn render_kitchen_sink_ssr_bundle() -> Result<SsrRenderResult, JsValue> {
    let mut s = WebAppSession::new_kitchen_sink(DEFAULT_SURFACE_ID, WebBackend::new(), Viewport { width: 1280.0, height: 800.0, scale_factor: 1.0 });
    s.render_initial().map_err(|e| JsValue::from_str(&format!("kitchen-sink SSR render failed: {e}")))?;
    Ok(SsrRenderResult::from_output(s.render_ssr()))
}

/// Live `NvWireFrame` binary WebSocket thin-client host with explicit shell table/system registrars.
#[cfg(feature = "dev")]
#[wasm_bindgen]
pub struct NvWebHost(nativeview_backend_web_runtime::PairedWebHost);

#[cfg(feature = "dev")]
#[wasm_bindgen]
impl NvWebHost {
    pub fn create_paired(mount_id: &str, token: &str) -> Result<NvWebHost, JsValue> {
        nativeview_backend_web_runtime::PairedWebHost::create_paired(mount_id, token, crate::register_dev_web_systems, nativeview_web_html::register_web_html_tables).map(Self)
    }
    pub fn connect_pair_ws(mount_id: &str, url: &str, token: &str) -> Result<NvWebHost, JsValue> {
        nativeview_backend_web_runtime::PairedWebHost::connect_pair_ws(mount_id, url, token, crate::register_dev_web_systems, nativeview_web_html::register_web_html_tables).map(Self)
    }
    pub fn attach_pair_socket(&self, socket: web_sys::WebSocket) { self.0.attach_pair_socket(socket); }
    pub fn build_pair_hello(&self) -> Vec<u8> { self.0.build_pair_hello() }
    pub fn on_pair_binary_message(&self, raw: &[u8]) -> Result<Vec<u8>, JsValue> { self.0.on_pair_binary_message(raw) }
    pub fn take_outbound_message(&self) -> Option<Vec<u8>> { self.0.take_outbound_message() }
    pub fn flush_dom_events(&self) -> Result<Option<Vec<u8>>, JsValue> { self.0.flush_dom_events() }
    pub fn dispatch_viewport_resize(&self, width: f32, height: f32) -> Result<Option<Vec<u8>>, JsValue> { self.0.dispatch_viewport_resize(width, height) }
    pub fn dispatch_keydown(&self, key: &str, meta: bool, ctrl: bool) -> Result<Option<Vec<u8>>, JsValue> { self.0.dispatch_keydown(key, meta, ctrl) }
    pub fn is_connected(&self) -> bool { self.0.is_connected() }
    pub fn session_id(&self) -> u32 { self.0.session_id() }
    pub fn frames_received(&self) -> u64 { self.0.frames_received() }
    pub fn node_count(&self) -> usize { self.0.node_count() }
    pub fn render_html(&self) -> String { self.0.render_html() }
    pub fn disconnect(&self) { self.0.disconnect(); }
}
