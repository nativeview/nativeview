//! App-agnostic browser `wasm32` `#[wasm_bindgen]` surface controller ([`WebAppController`]) and
//! registry-driven boot/hydration/SSR entrypoints delegating to [`nativeview_backend_web_runtime`].

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{ColorScheme, NvMapEntry, NvPropsRef, NvValue, SurfaceId};
use nativeview_backend_web::WebBackend;
#[cfg(feature = "ssr")]
use nativeview_backend_web_runtime::SsrRenderResult;
use nativeview_backend_web_runtime::{
    active_shell_count_raw, active_surface_ids_raw, start_surface_app_with_mode, MountHook,
    MountMode, SurfaceRuntimeHooks, WebAppSession, WebSurfaceController, DEFAULT_SURFACE_ID,
};
use nativeview_engine::Viewport;
#[cfg(feature = "inspector")]
use nativeview_inspector_web::{InspectorFlags, WebBackendInspectorExt};
use nativeview_island_web::IslandMountHandle;
use wasm_bindgen::prelude::*;

#[cfg(feature = "host-hybrid-web")]
use crate::app_sessions::WebAppSessionExt;
#[cfg(feature = "host-hybrid-web")]
use crate::host_services::{
    wasm_drain::{install_web_host_drain, SurfaceHostGuard},
    WebHostServices,
};
use crate::registry::{find_app, registered_apps_json, AttachTvExtensionFn, WebTvExtension};
#[cfg(not(feature = "host-hybrid-web"))]
use crate::wasm_appearance::install_standalone_theme_watcher;
use crate::wasm_appearance::{
    dispatch_appearance, live_theme, resolve_theme, subscribe_host_theme_channel, HostThemeOverride,
};

#[cfg(feature = "inspector")]
pub(crate) fn set_inspector_flags_synced(session: &mut WebAppSession, flags: InspectorFlags) -> InspectorFlags {
    let ptr: *const nativeview_store::NodeStore = session.store();
    // SAFETY: `ptr` references `session.app`'s store while `backend_mut()` mutates disjoint `session.backend`.
    session.backend_mut().set_inspector_flags_with_store(unsafe { &*ptr }, flags);
    session.backend().inspector_flags()
}

#[cfg(feature = "inspector")]
pub(crate) fn toggle_inspector_synced(session: &mut WebAppSession) -> InspectorFlags {
    let ptr: *const nativeview_store::NodeStore = session.store();
    // SAFETY: `ptr` references `session.app`'s store while `backend_mut()` mutates disjoint `session.backend`.
    session.backend_mut().toggle_inspector_with_store(unsafe { &*ptr })
}

#[cfg(feature = "inspector")]
fn install_inspector_hooks(
    window: &web_sys::Window,
    mount_root: &web_sys::Element,
    session: &Rc<RefCell<WebAppSession>>,
    suspended: Rc<Cell<bool>>,
) -> Option<nativeview_inspector_web::InspectorShortcutGuard> {
    let (weak_close, owner_key) = (Rc::downgrade(session), Rc::as_ptr(session) as usize);
    session.borrow_mut().backend_mut().set_inspector_on_close(Some(Rc::new(move || {
        let weak = weak_close.clone();
        nativeview_backend_web::microtask::enqueue_microtask(owner_key, move || {
            if let Some(s) = weak.upgrade()
                && let Ok(mut g) = s.try_borrow_mut()
                && g.backend().inspector_flags().is_empty()
            {
                set_inspector_flags_synced(&mut g, InspectorFlags::NONE);
            }
        });
    })));
    let weak_key = Rc::downgrade(session);
    nativeview_inspector_web::install_inspector_shortcut(window, mount_root, suspended, move || {
        weak_key.upgrade().is_some_and(|s| {
            s.try_borrow_mut().is_ok_and(|mut g| {
                let _ = toggle_inspector_synced(&mut g);
                true
            })
        })
    })
}

#[wasm_bindgen]
pub fn active_surface_ids() -> Vec<u32> { active_surface_ids_raw() }

#[wasm_bindgen]
pub fn active_shell_count() -> usize { active_shell_count_raw() }

/// Returns the JSON array of web applications registered in this bundle (`slug`, `appName`,
/// `label`, `title`, `brandTitle`, `schemaVersion`, `supportsTvMode`).
#[wasm_bindgen]
pub fn registered_web_apps() -> String { registered_apps_json() }

/// Browser `wasm_bindgen` controller handle for one mounted `nativeview-web-shell` surface.
#[wasm_bindgen]
pub struct WebAppController {
    inner: WebSurfaceController,
    tv: Option<Rc<dyn WebTvExtension>>,
    theme_override: HostThemeOverride,
    system_env: std::sync::Arc<nativeview_system_env_web::WebSystemEnv>,
}

#[cfg(feature = "dev")]
impl WebAppController {
    pub(crate) fn inner_session(&self) -> Rc<RefCell<WebAppSession>> {
        Rc::clone(self.inner.session())
    }
}

impl IslandMountHandle for WebAppController {
    fn set_suspended(&self, paused: bool) { self.inner.set_suspended(paused); }
    fn clear_snapshot(&self) { self.inner.clear_snapshot(); }
    fn unmount(&self) { self.inner.unmount(); }
    fn is_hydrated(&self) -> bool { self.inner.is_hydrated() }
    fn hydration_mismatch_count(&self) -> usize { self.inner.hydration_mismatch_count() }
}

macro_rules! delegate_wasm {
    ($ty:ty, $field:tt, {
        $($(#[$m:meta])* $name:ident($($arg:ident: $aty:ty),*) -> $ret:ty;)*
    }) => {
        #[wasm_bindgen]
        impl $ty {
            $($(#[$m])* pub fn $name(&self, $($arg: $aty),*) -> $ret { self.$field.$name($($arg),*) })*
        }
    };
}

delegate_wasm!(WebAppController, inner, {
    #[wasm_bindgen(getter)] app_name() -> String;
    #[wasm_bindgen(getter)] mount_id() -> String;
    #[wasm_bindgen(getter)] surface_id() -> u32;
    node_count() -> usize;
    #[cfg(feature = "ssr")]
    render_html() -> String;
    #[cfg(feature = "ssr")]
    render_ssr_bundle() -> SsrRenderResult;
    is_hydrated() -> bool;
    hydration_mismatch_count() -> usize;
    hydration_mismatch_details() -> String;
    hydration_adopted_count() -> usize;
    hydration_replaced_count() -> usize;
    hydration_seeded_rules() -> usize;
    stylesheet_rule_count() -> usize;
    hydration_replayed_events() -> usize;
    hydration_reconciled_dirty_controls() -> usize;
    restored_from_snapshot() -> bool;
    save_snapshot_now() -> bool;
    clear_snapshot() -> ();
    keyboard_inset_height() -> f32;
    keyboard_visible() -> bool;
    keyboard_os_resize() -> bool;
    dispatch_viewport_resize(w: f32, h: f32) -> Result<bool, JsValue>;
    dispatch_keydown(key: &str, meta: bool, ctrl: bool) -> Result<bool, JsValue>;
    set_suspended(paused: bool) -> ();
    unmount() -> ();
    read_dropped_file(handle_id: u64) -> Result<js_sys::Promise, JsValue>;
    dropped_file_count() -> usize;
    has_drag_source_listeners() -> bool;
    has_drop_target_listeners() -> bool;
    has_any_drag_listeners() -> bool;
    has_layout_observer() -> bool;
    layout_observer_count() -> usize;
});

#[wasm_bindgen]
impl WebAppController {
    /// The browser signal the soft keyboard is read from (`virtual-keyboard`, `visual-viewport`).
    pub fn keyboard_tier(&self) -> String { self.inner.keyboard_tier().to_owned() }
    /// Applies a soft-keyboard mode by name (`auto`, `overlay`, `resize`); `false` for unknown names.
    pub fn set_keyboard_mode(&self, name: &str) -> bool {
        nativeview_abi::keyboard::KeyboardMode::from_name(name).map(|m| self.inner.set_keyboard_mode(m)).is_some()
    }
    #[cfg(feature = "inspector")]
    pub fn inspector_flags(&self) -> u8 { self.inner.session().borrow().backend().inspector_flags().bits() }
    #[cfg(feature = "inspector")]
    pub fn set_inspector_flags(&self, flags: u8) -> u8 {
        set_inspector_flags_synced(&mut self.inner.session().borrow_mut(), InspectorFlags::from_bits_truncate(flags)).bits()
    }
    #[cfg(feature = "inspector")]
    pub fn toggle_inspector(&self) -> u8 { toggle_inspector_synced(&mut self.inner.session().borrow_mut()).bits() }
    #[cfg(all(feature = "dev", feature = "inspector"))]
    pub fn debug_set_inspector_flags_no_store(&self, flags: u8) -> u8 {
        let mut s = self.inner.session().borrow_mut();
        s.backend_mut().set_inspector_flags(InspectorFlags::from_bits_truncate(flags));
        s.backend().inspector_flags().bits()
    }
    pub fn set_tv_mode(&self, enabled: bool) -> bool { self.tv.as_ref().is_some_and(|tv| tv.set_enabled(enabled)) }
    pub fn tv_mode_enabled(&self) -> bool { self.tv.as_ref().is_some_and(|tv| tv.is_enabled()) }
    pub fn tv_platform(&self) -> String { self.tv.as_ref().map_or_else(|| "Standard".to_owned(), |tv| tv.platform_name()) }
    pub fn tv_last_action(&self) -> String { self.tv.as_ref().map_or_else(String::new, |tv| tv.last_action()) }
    pub fn tv_action_log(&self) -> String { self.tv.as_ref().map_or_else(String::new, |tv| tv.action_log()) }
    pub fn tv_clear_action_log(&self) { if let Some(tv) = self.tv.as_ref() { tv.clear_action_log(); } }
    pub fn tv_controller_released(&self) -> bool { self.tv.as_ref().is_none_or(|tv| tv.controller_released()) }
    pub fn set_prop(&self, key: &str, value: &str) -> Result<bool, JsValue> {
        let mut s = self.inner.session().borrow_mut();
        let entries = [NvMapEntry::new(key, NvValue::from_str(value))];
        // SAFETY: the entry and both borrowed strings are live until set_props returns.
        let mut changed = s.set_props(unsafe { NvPropsRef::from_slice(&entries) });
        if key == "theme" {
            changed |= crate::appearance::set_theme_prop(
                &mut s, &self.theme_override, value, live_theme(&self.system_env),
            );
        }
        if changed {
            s.render_and_submit()
                .map_err(|e| JsValue::from_str(&format!("set_prop render failed: {e}")))?;
        }
        Ok(changed)
    }
}

fn apply_props_to_session(session: &mut WebAppSession, props: &[(String, String)]) -> bool {
    if props.is_empty() {
        return false;
    }
    let entries: Vec<_> = props.iter().map(|(k, v)| NvMapEntry::new(k, NvValue::from_str(v))).collect();
    // SAFETY: the entries and the borrowed strings in props live through this call.
    session.set_props(unsafe { NvPropsRef::from_slice(&entries) })
}

fn browser_search_launch_props() -> Vec<(String, String)> {
    let Some(search) = web_sys::window().and_then(|w| w.location().search().ok()) else {
        return Vec::new();
    };
    nativeview_island::IslandConfig::parse(&search).launch_props()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn start_shell_surface<F: FnOnce(SurfaceId, WebBackend, Viewport) -> WebAppSession>(
    app_name: &'static str,
    surface_id: SurfaceId,
    mount_id: &str,
    ws_url: Option<String>,
    hydrate: bool,
    mode: MountMode,
    build_session: F,
    mount_hook: Option<MountHook>,
    attach_tv: Option<AttachTvExtensionFn>,
    on_live_mount: Option<crate::registry::LiveMountFn>,
    initial_props: Vec<(String, String)>,
) -> Result<WebAppController, JsValue> {
    let scheme = initial_props.iter().find(|(key, _)| key == "theme").and_then(|(_, v)| ColorScheme::parse(v));
    let host_theme_override: HostThemeOverride = Rc::new(Cell::new((scheme, None)));
    #[cfg(feature = "host-hybrid-web")]
    let web_host = WebHostServices::new_for_surface(nativeview_abi::SurfaceToken::new(
        surface_id,
        nativeview_backend_web_runtime::next_web_surface_gen(),
    ));
    #[cfg(feature = "host-hybrid-web")]
    let system_env = std::sync::Arc::clone(web_host.system_env());
    #[cfg(not(feature = "host-hybrid-web"))]
    let system_env = std::sync::Arc::new(nativeview_system_env_web::WebSystemEnv::default());
    #[cfg(feature = "host-hybrid-web")]
    let host_guard_slot: Rc<RefCell<Option<SurfaceHostGuard>>> = Rc::default();
    let tv_slot: Rc<RefCell<Option<Rc<dyn WebTvExtension>>>> = Rc::default();

    let initial_props = Rc::new(initial_props);
    let pre_boot_props = Rc::clone(&initial_props);
    let pre_boot_appearance = Rc::clone(&host_theme_override);
    #[cfg(feature = "host-hybrid-web")]
    let web_host_pre = std::sync::Arc::clone(&web_host);
    let on_pre_boot_session = Box::new(move |session: &mut WebAppSession, should_hydrate: bool| {
        session.app_mut().bind_appearance_override(pre_boot_appearance);
        #[cfg(feature = "inspector")]
        session.set_on_unbind(Some(Box::new(|b: &mut WebBackend| b.set_inspector_flags(InspectorFlags::NONE))));
        #[cfg(feature = "host-hybrid-web")]
        if !should_hydrate { session.bind_web_host_services(std::sync::Arc::clone(&web_host_pre)); }
        if !should_hydrate {
            let _ = apply_props_to_session(session, &pre_boot_props);
        }
    });

    #[cfg(feature = "host-hybrid-web")]
    let (wh_m, g_m, th_m) = (std::sync::Arc::clone(&web_host), Rc::clone(&host_guard_slot), Rc::clone(&host_theme_override));
    let on_mounted: MountHook = Box::new(move |mounted| {
        #[cfg(feature = "host-hybrid-web")]
        {
            *g_m.borrow_mut() = Some(install_web_host_drain(
                surface_id, std::sync::Arc::clone(&wh_m), Rc::downgrade(mounted.session()), Rc::clone(&th_m),
            ));
        }
        if let Some(hook) = mount_hook { hook(mounted); }
    });

    #[cfg(feature = "host-hybrid-web")]
    let wh_b = std::sync::Arc::clone(&web_host);
    let env_boot = std::sync::Arc::clone(&system_env);
    let boot_appearance = Rc::clone(&host_theme_override);
    let on_boot_ready = Box::new(move |guard: &mut WebAppSession, _window: &web_sys::Window, should_hydrate: bool| {
        #[cfg(feature = "host-hybrid-web")]
        if should_hydrate && guard.bind_web_host_services(std::sync::Arc::clone(&wh_b)) {
            guard.render_initial().map_err(|e| JsValue::from_str(&format!("post-hydration host render failed: {e}")))?;
        }
        if should_hydrate && apply_props_to_session(guard, &initial_props) {
            guard.render_and_submit().map_err(|e| JsValue::from_str(&format!("post-hydration set_props render failed: {e}")))?;
        }
        dispatch_appearance(guard, resolve_theme(&boot_appearance, live_theme(&env_boot)));
        #[cfg(feature = "host-splash")]
        {
            let _ = nativeview_splash_web::notify_first_frame();
        }
        Ok(())
    });

    let theme_override = Rc::clone(&host_theme_override);
    let env = std::sync::Arc::clone(&system_env);
    let tv_slot_attach = Rc::clone(&tv_slot);
    let on_attach_guards = Box::new(move |window: &web_sys::Window, container: &web_sys::Element, session: &Rc<RefCell<WebAppSession>>, suspended: Rc<Cell<bool>>, trigger: Option<nativeview_backend_web_runtime::SnapshotTrigger>| {
        let mut guards: Vec<Box<dyn Any>> = Vec::new();
        if let Some(on_live_mount) = on_live_mount {
            on_live_mount(container);
        }
        #[cfg(feature = "inspector")]
        if let Some(g) = install_inspector_hooks(window, container, session, suspended) { guards.push(Box::new(g)); }
        #[cfg(not(feature = "inspector"))]
        let _ = &suspended;
        if let Some(sub) = subscribe_host_theme_channel(window, Rc::downgrade(session), Rc::clone(&host_theme_override), std::sync::Arc::clone(&system_env)) {
            guards.push(Box::new(sub));
        }
        #[cfg(not(feature = "host-hybrid-web"))]
        guards.push(Box::new(install_standalone_theme_watcher(Rc::downgrade(session), Rc::clone(&host_theme_override))));
        #[cfg(feature = "host-hybrid-web")]
        if let Some(g) = host_guard_slot.borrow_mut().take() { guards.push(Box::new(g)); }
        let on_teardown: Option<Box<dyn FnOnce()>> = attach_tv.map(|attach_fn| {
            let tv: Rc<dyn WebTvExtension> = Rc::from(attach_fn(window, container, session, trigger));
            *tv_slot_attach.borrow_mut() = Some(Rc::clone(&tv));
            Box::new(move || tv.teardown()) as Box<dyn FnOnce()>
        });
        (guards, on_teardown)
    });

    let inner = start_surface_app_with_mode(
        app_name, surface_id, mount_id, ws_url, hydrate, mode, build_session,
        SurfaceRuntimeHooks {
            on_pre_boot_session: Some(on_pre_boot_session),
            on_mounted: Some(on_mounted),
            on_boot_ready: Some(on_boot_ready),
            on_attach_guards: Some(on_attach_guards),
        },
    )?;
    Ok(WebAppController { inner, tv: tv_slot.borrow_mut().take(), theme_override, system_env: env })
}

fn parse_surface_id(surface_id: u32) -> Result<SurfaceId, JsValue> {
    SurfaceId::from_raw(surface_id)
        .ok_or_else(|| JsValue::from_str("surface_id must have a non-zero 24-bit index"))
}

fn resolve_app(slug: &str) -> Result<crate::registry::WebAppDescriptor, JsValue> {
    find_app(slug).ok_or_else(|| {
        JsValue::from_str(&format!("nativeview-web-shell bundle does not include app '{slug}'"))
    })
}

fn boot_web_app(slug: &str, sid: u32, mount_id: &str, ws_url: Option<String>, hydrate: bool) -> Result<WebAppController, JsValue> {
    let app = resolve_app(slug)?;
    let launch_props = browser_search_launch_props();
    start_shell_surface(app.app_name, parse_surface_id(sid)?, mount_id, ws_url, hydrate, MountMode::Standalone, move |s, b, v| app.build_session(s, b, v), None, app.attach_tv, app.on_live_mount, launch_props)
}

#[cfg(feature = "ssr")]
fn render_ssr_session(slug: &str, kind: &str) -> Result<WebAppSession, JsValue> {
    let app = resolve_app(slug)?;
    let mut s = app.build_session(DEFAULT_SURFACE_ID, WebBackend::new(), Viewport { width: 1280.0, height: 800.0, scale_factor: 1.0 });
    s.render_initial().map_err(|e| JsValue::from_str(&format!("{} {kind} render failed: {e}", app.slug)))?;
    Ok(s)
}

#[wasm_bindgen]
pub fn start_web_app(slug: &str, mount_id: &str, ws_url: Option<String>) -> Result<WebAppController, JsValue> {
    boot_web_app(slug, DEFAULT_SURFACE_ID.raw(), mount_id, ws_url, false)
}
#[wasm_bindgen]
pub fn start_web_app_on_surface(slug: &str, sid: u32, mount_id: &str, ws_url: Option<String>) -> Result<WebAppController, JsValue> {
    boot_web_app(slug, sid, mount_id, ws_url, false)
}
#[cfg(feature = "hydrate")]
#[wasm_bindgen]
pub fn hydrate_web_app(slug: &str, mount_id: &str, ws_url: Option<String>) -> Result<WebAppController, JsValue> {
    boot_web_app(slug, DEFAULT_SURFACE_ID.raw(), mount_id, ws_url, true)
}
#[cfg(feature = "hydrate")]
#[wasm_bindgen]
pub fn hydrate_web_app_on_surface(slug: &str, sid: u32, mount_id: &str, ws_url: Option<String>) -> Result<WebAppController, JsValue> {
    boot_web_app(slug, sid, mount_id, ws_url, true)
}
#[cfg(feature = "ssr")]
#[wasm_bindgen]
pub fn render_web_app_ssr_bundle(slug: &str) -> Result<SsrRenderResult, JsValue> {
    Ok(SsrRenderResult::from_output(render_ssr_session(slug, "SSR")?.render_ssr()))
}
#[cfg(feature = "ssr")]
#[wasm_bindgen]
pub fn render_web_app_ssr_document(slug: &str, title: &str) -> Result<String, JsValue> {
    Ok(render_ssr_session(slug, "SSR document")?.render_ssr_document(&nativeview_backend_web::SsrDocumentOptions { title: title.to_owned(), ..Default::default() }))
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
}

#[cfg(feature = "dev")]
delegate_wasm!(NvWebHost, 0, {
    attach_pair_socket(socket: web_sys::WebSocket) -> ();
    build_pair_hello() -> Vec<u8>;
    on_pair_binary_message(raw: &[u8]) -> Result<Vec<u8>, JsValue>;
    take_outbound_message() -> Option<Vec<u8>>;
    flush_dom_events() -> Result<Option<Vec<u8>>, JsValue>;
    dispatch_viewport_resize(width: f32, height: f32) -> Result<Option<Vec<u8>>, JsValue>;
    dispatch_keydown(key: &str, meta: bool, ctrl: bool) -> Result<Option<Vec<u8>>, JsValue>;
    is_connected() -> bool;
    session_id() -> u32;
    frames_received() -> u64;
    node_count() -> usize;
    render_html() -> String;
    disconnect() -> ();
});
