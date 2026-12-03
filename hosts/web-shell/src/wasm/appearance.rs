//! Browser OS appearance → app host events: the `prefers-color-scheme`, `prefers-contrast` and
//! `prefers-reduced-motion` media queries become one `nve_system_env::ThemeSnapshot`, delivered
//! through `NveApp::dispatch_host_events` at boot and on every OS change, so embedded apps follow
//! the four OS polarities like native hosts do.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use nve_abi::{ColorScheme, ContrastLevel, NVE_DIRECT_EVENT_FLAG_RETAINED};
use nve_system_env::{
    RawThemeSnapshot, SystemEnvThemeChangedEvent, ThemeSnapshot, EVENT_THEME_CHANGED,
    NVE_MOD_SYSTEM_ENV_SERVICE_ID,
};
use wasm_bindgen::closure::Closure;
#[cfg(not(feature = "web-host-services"))]
use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;

use crate::session::WebAppSession;

/// Host-supplied `(color_scheme, contrast)` override delivered over `CHANNEL_ID_THEME`.
pub(crate) type HostThemeOverride = Rc<Cell<Option<(Option<ColorScheme>, ContrastLevel)>>>;

/// Applies `override_slot` onto any drained `EVENT_THEME_CHANGED` Direct-FFI events so live OS
/// media-query changes preserve the host's chosen polarity and contrast while updating other fields.
#[cfg(feature = "web-host-services")]
pub(crate) fn apply_host_theme_override_to_events(
    services: &crate::host::services::WebHostServices,
    override_slot: &HostThemeOverride,
    evs: &mut [crate::host::direct::WebDirectEvent],
) {
    let Some((scheme, contrast)) = override_slot.get() else {
        return;
    };
    for ev in evs.iter_mut() {
        if ev.service_id == NVE_MOD_SYSTEM_ENV_SERVICE_ID
            && ev.event_id == EVENT_THEME_CHANGED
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

/// Subscribes this surface to `document.__nveHost` `CHANNEL_ID_THEME` (`12`-byte `ThemeSnapshot`),
/// merging only `(color_scheme, contrast)` onto the current browser snapshot so reduced-motion,
/// reduced-transparency, font scale, DPR, and accent stay intact.
pub(crate) fn subscribe_host_theme_channel(
    window: &web_sys::Window,
    session: Weak<RefCell<WebAppSession>>,
    theme_override: HostThemeOverride,
    #[cfg(feature = "web-host-services")] web_host: std::sync::Arc<
        crate::host::services::WebHostServices,
    >,
) -> Option<nve_backend_web::document_host::ChannelSubscription> {
    let doc = window.document()?;
    #[cfg(not(feature = "web-host-services"))]
    let window_for_theme = window.clone();
    let cb = Closure::<nve_backend_web::document_host::ChannelHandler>::new(
        move |bytes: js_sys::Uint8Array| {
            let raw = bytes.to_vec();
            let Ok(incoming) = ThemeSnapshot::from_repr_c_bytes(&raw) else {
                return;
            };
            theme_override.set(Some((incoming.color_scheme, incoming.contrast)));
            #[cfg(feature = "web-host-services")]
            let mut merged = web_host.system_env().current_theme();
            #[cfg(not(feature = "web-host-services"))]
            let mut merged = browser_theme_snapshot(&window_for_theme);
            merged.color_scheme = incoming.color_scheme;
            merged.contrast = incoming.contrast;
            #[cfg(feature = "web-host-services")]
            web_host.system_env().set_theme(merged);
            if let Some(session) = session.upgrade()
                && let Ok(mut guard) = session.try_borrow_mut()
            {
                dispatch_appearance(&mut guard, merged);
            }
        },
    );
    Some(nve_backend_web::document_host::subscribe_channel(
        &doc,
        nve_interop::CHANNEL_ID_THEME,
        cb,
    ))
}

#[cfg(not(feature = "web-host-services"))]
const DARK_QUERY: &str = "(prefers-color-scheme: dark)";
#[cfg(not(feature = "web-host-services"))]
const CONTRAST_QUERY: &str = "(prefers-contrast: more)";
#[cfg(not(feature = "web-host-services"))]
const REDUCED_MOTION_QUERY: &str = "(prefers-reduced-motion: reduce)";

#[cfg(not(feature = "web-host-services"))]
fn query_matches(window: &web_sys::Window, query: &str) -> bool {
    window.match_media(query).ok().flatten().is_some_and(|mql| mql.matches())
}

/// The browser's current appearance as a host [`ThemeSnapshot`] (accent and scale fields keep
/// their defaults: the apps own their accents, and the viewport carries the scale factor).
#[cfg(not(feature = "web-host-services"))]
pub(crate) fn browser_theme_snapshot(window: &web_sys::Window) -> ThemeSnapshot {
    ThemeSnapshot {
        color_scheme: Some(if query_matches(window, DARK_QUERY) { ColorScheme::Dark } else { ColorScheme::Light }),
        contrast: if query_matches(window, CONTRAST_QUERY) { ContrastLevel::High } else { ContrastLevel::Standard },
        reduced_motion: query_matches(window, REDUCED_MOTION_QUERY),
        ..ThemeSnapshot::default()
    }
}

/// Delivers `theme` to the session's app as a canonical Direct-FFI `theme_changed` retained event
/// (rendering when the UI changed); failures are logged. Appearance is host environment, not app
/// state, so it schedules no snapshot.
pub(crate) fn dispatch_appearance(session: &mut WebAppSession, theme: ThemeSnapshot) {
    let ev = SystemEnvThemeChangedEvent {
        snapshot: RawThemeSnapshot::from(theme),
    };
    let Ok(payload) = nve_abi::codec::try_write_fixed::<12>(|w| nve_abi::codec::NveEncode::encode(&ev, w)) else {
        return;
    };
    if let Err(err) = session.dispatch_direct_event(
        NVE_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        NVE_DIRECT_EVENT_FLAG_RETAINED,
        &payload,
    ) {
        web_sys::console::error_1(&JsValue::from_str(&format!("[NVE Web] appearance: {err}")));
    }
}

/// Keeps the `change` listeners of the appearance media queries alive; dropping it detaches them.
#[cfg(not(feature = "web-host-services"))]
pub(crate) struct AppearanceListener {
    queries: Vec<web_sys::MediaQueryList>,
    on_change: Closure<dyn FnMut(web_sys::Event)>,
}

#[cfg(not(feature = "web-host-services"))]
impl Drop for AppearanceListener {
    fn drop(&mut self) {
        for mql in &self.queries {
            let _ = mql.remove_event_listener_with_callback("change", self.on_change.as_ref().unchecked_ref());
        }
    }
}

/// Calls `on_change` with the fresh [`browser_theme_snapshot`] whenever any appearance query flips.
#[cfg(not(feature = "web-host-services"))]
pub(crate) fn install_appearance_listener<F>(window: &web_sys::Window, on_change: F) -> Option<AppearanceListener>
where
    F: Fn(ThemeSnapshot) + 'static,
{
    let win = window.clone();
    let on_change = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {
        on_change(browser_theme_snapshot(&win));
    });
    let queries: Vec<web_sys::MediaQueryList> = [DARK_QUERY, CONTRAST_QUERY, REDUCED_MOTION_QUERY]
        .into_iter()
        .filter_map(|q| window.match_media(q).ok().flatten())
        .filter(|mql| mql.add_event_listener_with_callback("change", on_change.as_ref().unchecked_ref()).is_ok())
        .collect();
    (!queries.is_empty()).then_some(AppearanceListener { queries, on_change })
}
