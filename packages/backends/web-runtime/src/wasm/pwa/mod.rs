//! Thin `wasm32` browser DOM bridge for [`nativeview_app::pwa`]: single long-lived prompt
//! dispatcher (zero self-dropping closures), ref-counted listeners, and synchronous waiting-SW
//! tracking (including `window.__nvSwReg` / `window.__nvSwRegistration` from HTML injection).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_app::pwa::{
    InstallPromptOutcome, PwaHostBridge, PwaInstallGuard, PwaInstallState, PwaUrlError,
    SwControllerChangeGuard, notify_install_state_change, notify_sw_controller_changed,
    pwa_install_state, register_pwa_host_bridge,
};
use wasm_bindgen::{JsCast, closure::Closure, prelude::*};

use crate::crash::ListenerRefCounter;

#[wasm_bindgen(inline_js = r#"
let nvDeferredInstall = null, nvWaitingSw = null, nvRegBound = false;
function nvTrackReg(reg) {
  if (!reg) return;
  if (typeof window !== "undefined") window.__nvSwReg = reg;
  if (reg.waiting) nvWaitingSw = reg.waiting;
  const watch = (w) => w && w.addEventListener && w.addEventListener("statechange", () => {
    if (w.state === "installed" && navigator.serviceWorker && navigator.serviceWorker.controller) nvWaitingSw = w;
    else if ((w.state === "activated" || w.state === "redundant") && nvWaitingSw === w) nvWaitingSw = null;
  });
  watch(reg.installing);
  if (reg.addEventListener) reg.addEventListener("updatefound", () => watch(reg.installing));
}
function nvSyncExistingReg() {
  if (nvRegBound) return;
  nvRegBound = true;
  try {
    if (typeof window !== "undefined") {
      if (window.__nvSwReg) nvTrackReg(window.__nvSwReg);
      if (window.__nvSwRegistration) Promise.resolve(window.__nvSwRegistration).then(nvTrackReg).catch(() => {});
    }
    const sw = typeof navigator !== "undefined" ? navigator.serviceWorker : null;
    if (sw && typeof sw.getRegistration === "function") sw.getRegistration().then(nvTrackReg).catch(() => {});
  } catch (_) {}
}
export function nvStoreBeforeInstallPrompt(ev) {
  try { if (ev && ev.preventDefault) ev.preventDefault(); nvDeferredInstall = ev || null; return !!nvDeferredInstall; } catch (_) { return false; }
}
export function nvClearDeferredInstallPrompt() { nvDeferredInstall = null; }
export function nvTriggerInstallPrompt(id, dispatch) {
  const ev = nvDeferredInstall; nvDeferredInstall = null;
  if (!ev || typeof ev.prompt !== "function") return false;
  try {
    const res = ev.prompt();
    const ch = ev.userChoice && typeof ev.userChoice.then === "function" ? ev.userChoice : Promise.resolve(res);
    Promise.resolve(ch).then((c) => dispatch(id, c && c.outcome === "accepted" ? "accepted" : "dismissed")).catch(() => dispatch(id, "unavailable"));
    return true;
  } catch (_) { return false; }
}
export function nvAttachSwControllerChange(cb) {
  try {
    const sw = typeof navigator !== "undefined" ? navigator.serviceWorker : null;
    if (!sw || typeof sw.addEventListener !== "function") return false;
    sw.addEventListener("controllerchange", cb);
    nvSyncExistingReg();
    return true;
  } catch (_) { return false; }
}
export function nvDetachSwControllerChange(cb) {
  try { const sw = typeof navigator !== "undefined" ? navigator.serviceWorker : null; if (sw && sw.removeEventListener) sw.removeEventListener("controllerchange", cb); } catch (_) {}
}
export function nvPostSwSkipWaiting() {
  try {
    nvSyncExistingReg();
    let w = nvWaitingSw;
    if (!w && typeof window !== "undefined") {
      const reg = window.__nvSwReg || window.__nvSwRegistration;
      if (reg && reg.waiting) w = reg.waiting;
    }
    if (!w || typeof w.postMessage !== "function") return false;
    nvWaitingSw = null;
    w.postMessage({ type: "NV_SKIP_WAITING" });
    return true;
  } catch (_) { return false; }
}
export function nvRegisterServiceWorker(url, scope) {
  try {
    const sw = typeof navigator !== "undefined" ? navigator.serviceWorker : null;
    if (!sw || typeof sw.register !== "function") return;
    const p = sw.register(url, { scope });
    if (typeof window !== "undefined") window.__nvSwRegistration = p;
    p.then(nvTrackReg).catch(() => {});
  } catch (_) {}
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = nvStoreBeforeInstallPrompt)]
    fn nv_store_before_install_prompt(ev: &JsValue) -> bool;
    #[wasm_bindgen(js_name = nvClearDeferredInstallPrompt)]
    fn nv_clear_deferred_install_prompt();
    #[wasm_bindgen(js_name = nvTriggerInstallPrompt)]
    fn nv_trigger_install_prompt(call_id: u64, dispatch: &js_sys::Function) -> bool;
    #[wasm_bindgen(js_name = nvAttachSwControllerChange)]
    fn nv_attach_sw_controller_change(cb: &js_sys::Function) -> bool;
    #[wasm_bindgen(js_name = nvDetachSwControllerChange)]
    fn nv_detach_sw_controller_change(cb: &js_sys::Function);
    #[wasm_bindgen(js_name = nvPostSwSkipWaiting)]
    fn nv_post_sw_skip_waiting() -> bool;
    #[wasm_bindgen(js_name = nvRegisterServiceWorker)]
    fn nv_register_service_worker(script_url: &str, scope: &str);
}

static NEXT_PROMPT_CALL_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
struct BrowserPwaState {
    install_refs: ListenerRefCounter,
    controller_refs: ListenerRefCounter,
    window: Option<web_sys::Window>,
    on_before_install: Option<Closure<dyn FnMut(web_sys::Event)>>,
    on_app_installed: Option<Closure<dyn FnMut(web_sys::Event)>>,
    on_controller_change: Option<Closure<dyn FnMut(JsValue)>>,
    prompt_dispatcher: Option<Closure<dyn FnMut(u64, String)>>,
    pending_prompts: BTreeMap<u64, Box<dyn FnOnce(InstallPromptOutcome)>>,
}

thread_local! {
    static BROWSER_PWA: RefCell<BrowserPwaState> = RefCell::new(BrowserPwaState::default());
}

struct BrowserPwaHostBridge;

impl PwaHostBridge for BrowserPwaHostBridge {
    fn acquire_install_listeners(&self) {
        BROWSER_PWA.with(|cell| {
            let mut st = cell.borrow_mut();
            let Some(window) = web_sys::window() else { return };
            if !st.install_refs.acquire() { return }
            let on_before = Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
                if nv_store_before_install_prompt(ev.as_ref()) {
                    notify_install_state_change(true, pwa_install_state().installed);
                }
            });
            let on_installed = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
                nv_clear_deferred_install_prompt();
                notify_install_state_change(false, true);
            });
            let _ = window.add_event_listener_with_callback("beforeinstallprompt", on_before.as_ref().unchecked_ref());
            let _ = window.add_event_listener_with_callback("appinstalled", on_installed.as_ref().unchecked_ref());
            st.window = Some(window);
            st.on_before_install = Some(on_before);
            st.on_app_installed = Some(on_installed);
        });
    }

    fn release_install_listeners(&self) {
        BROWSER_PWA.with(|cell| {
            let mut st = cell.borrow_mut();
            if !st.install_refs.release() { return }
            if let Some(w) = st.window.take() {
                if let Some(cb) = st.on_before_install.take() {
                    let _ = w.remove_event_listener_with_callback("beforeinstallprompt", cb.as_ref().unchecked_ref());
                }
                if let Some(cb) = st.on_app_installed.take() {
                    let _ = w.remove_event_listener_with_callback("appinstalled", cb.as_ref().unchecked_ref());
                }
            }
        });
    }

    fn acquire_controller_listener(&self) {
        BROWSER_PWA.with(|cell| {
            let mut st = cell.borrow_mut();
            if !st.controller_refs.acquire() { return }
            let cb = Closure::<dyn FnMut(JsValue)>::new(move |_| notify_sw_controller_changed());
            if nv_attach_sw_controller_change(cb.as_ref().unchecked_ref()) {
                st.on_controller_change = Some(cb);
            }
        });
    }

    fn release_controller_listener(&self) {
        BROWSER_PWA.with(|cell| {
            let mut st = cell.borrow_mut();
            if st.controller_refs.release() && let Some(cb) = st.on_controller_change.take() {
                nv_detach_sw_controller_change(cb.as_ref().unchecked_ref());
            }
        });
    }

    fn trigger_install_prompt(&self, on_outcome: Box<dyn FnOnce(InstallPromptOutcome)>) -> bool {
        let id = NEXT_PROMPT_CALL_ID.fetch_add(1, Ordering::Relaxed);
        let fn_ref: js_sys::Function = BROWSER_PWA.with(|cell| {
            let mut st = cell.borrow_mut();
            st.pending_prompts.insert(id, on_outcome);
            let disp = st.prompt_dispatcher.get_or_insert_with(|| {
                Closure::<dyn FnMut(u64, String)>::new(move |cid: u64, raw: String| {
                    if let Some(cb) = BROWSER_PWA.with(|c| c.borrow_mut().pending_prompts.remove(&cid)) {
                        cb(match raw.as_str() {
                            "accepted" => InstallPromptOutcome::Accepted,
                            "dismissed" => InstallPromptOutcome::Dismissed,
                            _ => InstallPromptOutcome::Unavailable,
                        });
                    }
                })
            });
            disp.as_ref().unchecked_ref::<js_sys::Function>().clone()
        });
        let started = nv_trigger_install_prompt(id, &fn_ref);
        if !started && let Some(cb) = BROWSER_PWA.with(|c| c.borrow_mut().pending_prompts.remove(&id)) {
            cb(InstallPromptOutcome::Unavailable);
        }
        started
    }

    fn post_skip_waiting(&self) -> bool { nv_post_sw_skip_waiting() }
    fn register_service_worker(&self, url: &str, scope: &str) { nv_register_service_worker(url, scope); }
}

static BRIDGE: BrowserPwaHostBridge = BrowserPwaHostBridge;

/// Registers the `wasm32` browser PWA host bridge with [`nativeview_app::pwa`].
pub fn ensure_browser_pwa_bridge() { register_pwa_host_bridge(&BRIDGE); }

/// Acquires browser `beforeinstallprompt`/`appinstalled` listeners and returns an RAII guard.
#[must_use]
pub fn install_pwa_prompt_listener<F: Fn(PwaInstallState) + Send + Sync + 'static>(on_change: F) -> PwaInstallGuard {
    ensure_browser_pwa_bridge();
    nativeview_app::pwa::install_pwa_prompt_listener(on_change)
}

/// Triggers the captured browser install prompt, preserving existing `installed` state if unavailable.
pub fn prompt_install<F: FnOnce(InstallPromptOutcome) + 'static>(on_outcome: F) -> bool {
    ensure_browser_pwa_bridge();
    nativeview_app::pwa::prompt_install(on_outcome)
}

/// Installs a browser `navigator.serviceWorker` `controllerchange` listener with RAII teardown.
#[must_use]
pub fn install_sw_controller_change_listener<F: Fn() + Send + Sync + 'static>(on_change: F) -> SwControllerChangeGuard {
    ensure_browser_pwa_bridge();
    nativeview_app::pwa::install_sw_controller_change_listener(on_change)
}

/// Sends `{ type: "NV_SKIP_WAITING" }` to an actually waiting Service Worker (`false` if none waiting).
pub fn request_sw_skip_waiting() -> bool {
    ensure_browser_pwa_bridge();
    nativeview_app::pwa::request_sw_skip_waiting()
}

/// Validates and registers an origin-root Service Worker script with `scope` (default `"/"`).
pub fn register_service_worker(script_url: &str, scope: Option<&str>) -> Result<(), PwaUrlError> {
    ensure_browser_pwa_bridge();
    nativeview_app::pwa::register_service_worker(script_url, scope)
}
