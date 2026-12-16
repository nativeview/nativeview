//! Browser OS appearance -> app host events and `document.__nvHost` `CHANNEL_ID_THEME` override,
//! backed by the browser system-env host ([`nativeview_system_env_web::WebSystemEnv`]).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use nativeview_abi::{ColorScheme, ContrastLevel, NV_DIRECT_EVENT_FLAG_RETAINED};
use nativeview_backend_web_runtime::WebAppSession;
use nativeview_system_env::{EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID, RawThemeSnapshot, SystemEnvBackend, SystemEnvThemeChangedEvent, ThemeSnapshot};
use nativeview_system_env_web::WebSystemEnv;
use wasm_bindgen::{JsValue, closure::Closure};

pub(crate) type HostThemeOverride = Rc<Cell<Option<(Option<ColorScheme>, ContrastLevel)>>>;

/// The live browser theme (defaults if the host cannot answer).
pub(crate) fn live_theme(system_env: &WebSystemEnv) -> ThemeSnapshot { SystemEnvBackend::get_theme(system_env).map(ThemeSnapshot::from).unwrap_or_default() }

#[cfg(feature = "host-hybrid-web")]
pub(crate) fn apply_host_theme_override_to_events(override_slot: &HostThemeOverride, evs: &mut [nativeview_backend_web_runtime::WebDirectEvent]) {
    let Some((scheme, contrast)) = override_slot.get() else { return };
    for ev in evs.iter_mut() {
        if ev.service_id == NV_MOD_SYSTEM_ENV_SERVICE_ID && ev.event_id == EVENT_THEME_CHANGED
            && let Ok(mut snap) = ThemeSnapshot::from_repr_c_bytes(&ev.payload)
        {
            snap.color_scheme = scheme;
            snap.contrast = contrast;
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
        let mut merged = live_theme(&system_env);
        merged.color_scheme = incoming.color_scheme;
        merged.contrast = incoming.contrast;
        if let Some(s) = session.upgrade() && let Ok(mut g) = s.try_borrow_mut() { dispatch_appearance(&mut g, merged); }
    });
    Some(nativeview_backend_web::document_host::subscribe_channel(&doc, nativeview_interop::CHANNEL_ID_THEME, cb))
}

/// Pins the document's `color-scheme` to the app's active scheme, so browser-drawn UI (canvas,
/// scrollbars, form controls) and Safari's automatic dark mode follow the app rather than the OS.
/// `None` (follow the OS) restores the base stylesheet's `light dark`.
fn sync_document_color_scheme(scheme: Option<ColorScheme>) {
    let Some(root) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.document_element()) else { return };
    let Some(style) = wasm_bindgen::JsCast::dyn_ref::<web_sys::HtmlElement>(&root).map(web_sys::HtmlElement::style) else { return };
    let _ = match scheme {
        Some(ColorScheme::Dark) => style.set_property("color-scheme", "dark"),
        Some(ColorScheme::Light) => style.set_property("color-scheme", "light"),
        None => style.remove_property("color-scheme").map(drop),
    };
}

pub(crate) fn dispatch_appearance(session: &mut WebAppSession, theme: ThemeSnapshot) {
    sync_document_color_scheme(theme.color_scheme);
    let ev = SystemEnvThemeChangedEvent { snapshot: RawThemeSnapshot::from(theme) };
    let Ok(payload) = nativeview_abi::codec::try_write_fixed::<12>(|w| nativeview_abi::codec::NvEncode::encode(&ev, w)) else { return };
    if let Err(err) = session.dispatch_direct_event(NV_MOD_SYSTEM_ENV_SERVICE_ID, EVENT_THEME_CHANGED, NV_DIRECT_EVENT_FLAG_RETAINED, &payload) {
        web_sys::console::error_1(&JsValue::from_str(&format!("[NV Web] appearance: {err}")));
    }
}

/// Without host services, browser theme changes reach the session straight from the system-env
/// host (with the host channel's override); `None` if the host cannot be created.
#[cfg(not(feature = "host-hybrid-web"))]
pub(crate) fn install_standalone_theme_watcher(session: Weak<RefCell<WebAppSession>>, theme_override: HostThemeOverride) -> Option<nativeview_system_env_web::SystemEnvObservation> {
    nativeview_system_env_web::observe(move |ev| {
        let nativeview_system_env::SystemEnvEvent::ThemeChanged(mut theme) = ev else { return };
        if let Some((s, ct)) = theme_override.get() { theme.color_scheme = s; theme.contrast = ct; }
        if let Some(s) = session.upgrade() && let Ok(mut g) = s.try_borrow_mut() { dispatch_appearance(&mut g, theme); }
    })
    .ok()
}
