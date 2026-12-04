//! Browser OS appearance -> app host events and `document.__nvHost` `CHANNEL_ID_THEME` override,
//! backed by [`nativeview_system_env_web::WebSystemEnv`] and [`nativeview_system_env_web::WebThemeWatcher`].

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use nativeview_abi::{ColorScheme, ContrastLevel, NV_DIRECT_EVENT_FLAG_RETAINED};
use nativeview_backend_web_runtime::WebAppSession;
use nativeview_system_env::{EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID, RawThemeSnapshot, SystemEnvThemeChangedEvent, ThemeSnapshot};
use nativeview_system_env_web::WebSystemEnv;
use wasm_bindgen::{JsValue, closure::Closure};

pub(crate) type HostThemeOverride = Rc<Cell<Option<(Option<ColorScheme>, ContrastLevel)>>>;

#[cfg(feature = "web-host-services")]
pub(crate) fn apply_host_theme_override_to_events(services: &crate::host_services::WebHostServices, override_slot: &HostThemeOverride, evs: &mut [nativeview_backend_web_runtime::WebDirectEvent]) {
    let Some((scheme, contrast)) = override_slot.get() else { return };
    for ev in evs.iter_mut() {
        if ev.service_id == NV_MOD_SYSTEM_ENV_SERVICE_ID && ev.event_id == EVENT_THEME_CHANGED
            && let Ok(mut snap) = ThemeSnapshot::from_repr_c_bytes(&ev.payload)
        {
            snap.color_scheme = scheme;
            snap.contrast = contrast;
            services.system_env().set_theme(snap);
            ev.payload.clear();
            ev.payload.extend_from_slice(&snap.to_repr_c_bytes());
        }
    }
}

pub(crate) fn subscribe_host_theme_channel(window: &web_sys::Window, session: Weak<RefCell<WebAppSession>>, theme_override: HostThemeOverride, system_env: Arc<WebSystemEnv>) -> Option<nativeview_backend_web::document_host::ChannelSubscription> {
    let doc = window.document()?;
    let cb = Closure::<nativeview_backend_web::document_host::ChannelHandler>::new(move |bytes: js_sys::Uint8Array| {
        let Ok(incoming) = ThemeSnapshot::from_repr_c_bytes(&bytes.to_vec()) else { return };
        theme_override.set(Some((incoming.color_scheme, incoming.contrast)));
        let mut merged = system_env.current_theme();
        merged.color_scheme = incoming.color_scheme;
        merged.contrast = incoming.contrast;
        system_env.set_theme(merged);
        if let Some(s) = session.upgrade() && let Ok(mut g) = s.try_borrow_mut() { dispatch_appearance(&mut g, merged); }
    });
    Some(nativeview_backend_web::document_host::subscribe_channel(&doc, nativeview_interop::CHANNEL_ID_THEME, cb))
}

pub(crate) fn dispatch_appearance(session: &mut WebAppSession, theme: ThemeSnapshot) {
    let ev = SystemEnvThemeChangedEvent { snapshot: RawThemeSnapshot::from(theme) };
    let Ok(payload) = nativeview_abi::codec::try_write_fixed::<12>(|w| nativeview_abi::codec::NvEncode::encode(&ev, w)) else { return };
    if let Err(err) = session.dispatch_direct_event(NV_MOD_SYSTEM_ENV_SERVICE_ID, EVENT_THEME_CHANGED, NV_DIRECT_EVENT_FLAG_RETAINED, &payload) {
        web_sys::console::error_1(&JsValue::from_str(&format!("[NV Web] appearance: {err}")));
    }
}

#[cfg(not(feature = "web-host-services"))]
pub(crate) struct StandaloneThemeGuard { key: usize, _watcher: nativeview_system_env_web::WebThemeWatcher }

#[cfg(not(feature = "web-host-services"))]
thread_local! {
    static THEME_CALLBACKS: RefCell<Vec<(usize, Box<dyn Fn(ThemeSnapshot)>)>> = const { RefCell::new(Vec::new()) };
}

#[cfg(not(feature = "web-host-services"))]
impl Drop for StandaloneThemeGuard {
    fn drop(&mut self) { THEME_CALLBACKS.with(|c| c.borrow_mut().retain(|(k, _)| *k != self.key)); }
}

#[cfg(not(feature = "web-host-services"))]
pub(crate) fn install_standalone_theme_watcher(env: Arc<WebSystemEnv>, session: Weak<RefCell<WebAppSession>>, theme_override: HostThemeOverride) -> StandaloneThemeGuard {
    let key = Arc::as_ptr(&env) as usize;
    THEME_CALLBACKS.with(|c| {
        let mut g = c.borrow_mut();
        g.retain(|(k, _)| *k != key);
        g.push((key, Box::new(move |mut theme: ThemeSnapshot| {
            if let Some((s, ct)) = theme_override.get() { theme.color_scheme = s; theme.contrast = ct; }
            if let Some(s) = session.upgrade() && let Ok(mut g) = s.try_borrow_mut() { dispatch_appearance(&mut g, theme); }
        })));
    });
    let watcher = nativeview_system_env_web::WebThemeWatcher::install_observer(env, Arc::new(move |ev| {
        if let nativeview_system_env_web::SystemEnvEvent::ThemeChanged(theme) = ev {
            THEME_CALLBACKS.with(|c| { if let Some((_, cb)) = c.borrow().iter().find(|(k, _)| *k == key) { cb(theme); } });
        }
    }));
    StandaloneThemeGuard { key, _watcher: watcher }
}
