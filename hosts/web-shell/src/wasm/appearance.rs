//! Browser OS appearance -> app host events and `document.__nvHost` `CHANNEL_ID_THEME` override,
//! backed by the browser system-env host ([`nativeview_system_env_web::WebSystemEnv`]).

use std::cell::RefCell;
use std::rc::Weak;
use std::sync::Arc;

use nativeview_backend_web_runtime::WebAppSession;
#[cfg(feature = "host-hybrid-web")]
use nativeview_system_env::{EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID};
use nativeview_system_env::{SystemEnvBackend, ThemeSnapshot};
use nativeview_system_env_web::WebSystemEnv;
use wasm_bindgen::JsValue;

pub(crate) use crate::appearance::{HostThemeOverride, resolve_theme};

/// The live browser theme (defaults if the host cannot answer).
pub(crate) fn live_theme(system_env: &WebSystemEnv) -> ThemeSnapshot { SystemEnvBackend::get_theme(system_env).map(ThemeSnapshot::from).unwrap_or_default() }

#[cfg(feature = "host-hybrid-web")]
pub(crate) fn apply_host_theme_override_to_events(override_slot: &HostThemeOverride, evs: &mut [nativeview_backend_web_runtime::WebDirectEvent]) {
    if override_slot.get() == (None, None) { return; }
    for ev in evs.iter_mut() {
        if ev.service_id == NV_MOD_SYSTEM_ENV_SERVICE_ID && ev.event_id == EVENT_THEME_CHANGED
            && let Ok(snap) = ThemeSnapshot::from_repr_c_bytes(&ev.payload)
        {
            let resolved = resolve_theme(override_slot, snap);
            if resolved != snap {
                ev.payload.clear();
                ev.payload.extend_from_slice(&resolved.to_repr_c_bytes());
            }
        }
    }
}

pub(crate) fn subscribe_host_theme_channel(window: &web_sys::Window, session: Weak<RefCell<WebAppSession>>, theme_override: HostThemeOverride, system_env: Arc<WebSystemEnv>) -> Option<nativeview_backend_web::document_host::ChannelSubscription> {
    let doc = window.document()?;
    Some(nativeview_backend_web::document_host::subscribe_channel_bytes(&doc, nativeview_interop::CHANNEL_ID_THEME, move |bytes: &[u8]| {
        let Ok(incoming) = ThemeSnapshot::from_repr_c_bytes(bytes) else { return };
        theme_override.set((incoming.color_scheme, Some(incoming.contrast)));
        let merged = resolve_theme(&theme_override, live_theme(&system_env));
        if let Some(s) = session.upgrade() && let Ok(mut g) = s.try_borrow_mut() { dispatch_appearance(&mut g, merged); }
    }))
}

pub(crate) fn dispatch_appearance(session: &mut WebAppSession, theme: ThemeSnapshot) {
    if crate::appearance::stage_appearance(session, theme)
        && let Err(err) = session.render_and_submit()
    {
        web_sys::console::error_1(&JsValue::from_str(&format!("[NV Web] appearance: {err}")));
    }
}

/// Without host services, browser theme changes reach the session straight from the system-env
/// host (with the host channel's override); `None` if the host cannot be created.
#[cfg(not(feature = "host-hybrid-web"))]
pub(crate) fn install_standalone_theme_watcher(session: Weak<RefCell<WebAppSession>>, theme_override: HostThemeOverride) -> Option<nativeview_system_env_web::SystemEnvObservation> {
    nativeview_system_env_web::observe(move |ev| {
        let nativeview_system_env::SystemEnvEvent::ThemeChanged(theme) = ev else { return };
        let theme = resolve_theme(&theme_override, theme);
        if let Some(s) = session.upgrade() && let Ok(mut g) = s.try_borrow_mut() { dispatch_appearance(&mut g, theme); }
    })
    .ok()
}
