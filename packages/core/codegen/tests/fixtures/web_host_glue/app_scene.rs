//! App-scene through `nativeview_app_scene_web::WebAppScene` (Rust state machine) and its shipped
//! `web/js/host.js` (browser realization), driven by `app_scene.mjs` on a fake DOM; plus the bytes of
//! `SurfaceOpenSpec::initial_props` a host keeps, and the per-call cost against the replaced glue.

use std::cell::RefCell;
use std::sync::Arc;

use nativeview_abi::{NvDirectEventSink, SurfaceId};
use nativeview_app_scene::{
    AppPresence, AppSceneBackend, AppSceneEvent, SceneState, ScreenRect, Size2f, SurfaceOpenSpec,
};
use nativeview_app_scene_web::WebAppScene;
use wasm_bindgen::prelude::*;

use crate::log;

mod keep {
    // A mock host of the real app-scene spec that keeps the spec it is given.
    nativeview_app_scene::export_app_scene_web_host!(nativeview_app_scene::spec, "/app_scene_keep_host.js");
    pub(super) use self::WebAppSceneHost as KeepHost;
}

thread_local! {
    static SCENE: RefCell<Option<Arc<WebAppScene>>> = const { RefCell::new(None) };
}

unsafe extern "C" fn record_scene(
    _ctx: *mut core::ffi::c_void,
    _target: nativeview_abi::SurfaceToken,
    _service: nativeview_abi::HostServiceId,
    event_id: u32,
    _flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
    match AppSceneEvent::read_direct(event_id, bytes) {
        Some(AppSceneEvent::SurfaceLifecycle { surface_id, kind }) => log(format!("scene {} {kind:?}", surface_id.raw())),
        Some(AppSceneEvent::SurfaceStateChanged { surface_id, state }) => log(format!("scene {} {state:?}", surface_id.raw())),
        Some(other) => log(format!("scene {other:?}")),
        None => log(format!("scene undecodable {event_id}")),
    }
    0
}

fn scene() -> Arc<WebAppScene> {
    SCENE.with(|s| Arc::clone(s.borrow().as_ref().expect("scene_new first")))
}

fn sid(raw: u32) -> SurfaceId {
    SurfaceId::from_raw(raw).expect("non-zero surface id")
}

#[wasm_bindgen]
pub fn scene_new() {
    let s = Arc::new(WebAppScene::new());
    s.set_event_sink(Some(NvDirectEventSink { sink_ctx: core::ptr::null_mut(), emit_fn: Some(record_scene) }));
    SCENE.with(|slot| *slot.borrow_mut() = Some(s));
}

#[wasm_bindgen]
pub fn scene_drop() {
    SCENE.with(|slot| slot.borrow_mut().take());
}

#[wasm_bindgen]
pub fn scene_caps() -> String {
    format!("{:?}", scene().capabilities())
}

/// Opens a `kind` surface (`primary`, `window`, `pip`, `popover`, `status`); `parent` anchors popovers.
#[wasm_bindgen]
pub fn scene_open(kind: &str, key: &str, title: &str, parent: u32, transient: bool, hibernate: bool) -> String {
    let mut spec = match kind {
        "primary" => SurfaceOpenSpec::primary(key, title, 800.0, 600.0),
        "window" => SurfaceOpenSpec::secondary_singleton(key, title, 640.0, 480.0),
        "pip" => SurfaceOpenSpec::picture_in_picture(key, title, 420.0, 240.0),
        "popover" => SurfaceOpenSpec::surface_flyout(key, sid(parent), ScreenRect::new(10.0, 20.0, 40.0, 20.0), Size2f::new(200.0, 120.0)),
        "status" => SurfaceOpenSpec::status_flyout(key, 1, None, Size2f::new(1200.0, 900.0)),
        other => panic!("unknown kind {other}"),
    };
    spec.title = title.to_owned();
    spec.dismiss = if transient { nativeview_app_scene::DismissPolicy::Transient } else { nativeview_app_scene::DismissPolicy::Manual };
    spec.singleton = true;
    spec.hibernate_on_dismiss = hibernate;
    format!("{:?}", scene().open_surface(spec).map(SurfaceId::raw))
}

#[wasm_bindgen]
pub fn scene_close(id: u32, force: bool) -> String {
    format!("{:?}", scene().close_surface(sid(id), force))
}

#[wasm_bindgen]
pub fn scene_focus(id: u32) -> String {
    format!("{:?}", scene().focus_surface(sid(id)))
}

#[wasm_bindgen]
pub fn scene_title(id: u32, title: &str) -> String {
    format!("{:?}", scene().set_surface_title(sid(id), title.to_owned()))
}

#[wasm_bindgen]
pub fn scene_bounds(id: u32, x: f32, y: f32, w: f32, h: f32) -> String {
    format!("{:?}", scene().set_surface_bounds(sid(id), ScreenRect::new(x, y, w, h)))
}

#[wasm_bindgen]
pub fn scene_hibernate(id: u32, hibernate: bool) -> String {
    let state = if hibernate { SceneState::Hibernated } else { SceneState::Normal };
    format!("{:?}", scene().set_surface_state(sid(id), state))
}

#[wasm_bindgen]
pub fn scene_badge(label: Option<String>) -> String {
    format!("{:?}", scene().set_app_badge(label))
}

#[wasm_bindgen]
pub fn scene_presence(accessory: bool) -> String {
    let p = if accessory { AppPresence::Accessory } else { AppPresence::Standard };
    format!("{:?}|{:?}", scene().set_app_presence(p), scene().request_app_quit())
}

#[wasm_bindgen]
pub fn scene_displays() -> String {
    format!("{:?}", scene().list_displays())
}

#[wasm_bindgen]
pub fn scene_intrinsic(id: u32, w: f32, h: f32) -> String {
    format!("{:?}", scene().apply_intrinsic_popup_size(sid(id), Size2f::new(w, h)))
}

#[wasm_bindgen]
pub fn scene_count() -> usize {
    scene().open_surface_count()
}

/// The host keeps the spec; Rust then zeroes and frees `initial_props`: the kept copy must be unchanged.
#[wasm_bindgen]
pub fn app_scene_keep_then_overwrite() -> String {
    use nativeview_app_scene::spec::AppSceneBackend as _;
    let mut props = vec![1u8, 2, 3, 4];
    let spec = SurfaceOpenSpec::primary("k", "K", 10.0, 10.0).with_initial_props(props.clone());
    let opened = keep::KeepHost.open_surface(spec);
    props.iter_mut().for_each(|b| *b = 0);
    drop(props);
    let _churn: Vec<Vec<u8>> = (0..64).map(|i| vec![0xAA; 1024 + i]).collect();
    format!("{opened:?}")
}

// ---- call cost against the replaced hand-written glue (copied from the deleted `wasm.rs`) --------

#[wasm_bindgen(inline_js = "
const entry = { kind: 'popover', handle: { style: {} } };
export function nv_old_probe_caps() {
  try {
    if (typeof window === 'undefined' || typeof document === 'undefined') return 0;
    let bits = 1;
    const action = (typeof chrome !== 'undefined' && chrome && chrome.action && typeof chrome.action.setBadgeText === 'function') ? chrome.action : null;
    if (action) bits |= 2;
    const proto = (window.location && window.location.protocol) || '';
    const isExtOrigin = proto === 'chrome-extension:' || proto === 'moz-extension:' || proto === 'safari-web-extension:';
    const hasRuntime = (typeof chrome !== 'undefined' && chrome && chrome.runtime) || (typeof browser !== 'undefined' && browser && browser.runtime);
    if (isExtOrigin && (action || hasRuntime)) bits |= 4;
    if (window.documentPictureInPicture && typeof window.documentPictureInPicture.requestWindow === 'function') bits |= 8;
    if (typeof navigator !== 'undefined' && typeof navigator.setAppBadge === 'function') bits |= 16;
    if (typeof HTMLElement !== 'undefined' && HTMLElement.prototype && typeof HTMLElement.prototype.showPopover === 'function') bits |= 32;
    if (typeof CSS !== 'undefined' && typeof CSS.supports === 'function' && (CSS.supports('backdrop-filter', 'blur(1px)') || CSS.supports('-webkit-backdrop-filter', 'blur(1px)'))) bits |= 64;
    return bits >>> 0;
  } catch (_) { return 0; }
}
export function nv_old_set_bounds(instance_id, surface_id, x, y, w, h) {
  try {
    if (!entry || !entry.handle) return false;
    entry.handle.style.left = Math.round(x) + 'px';
    entry.handle.style.top = Math.round(y) + 'px';
    entry.handle.style.width = Math.max(1, Math.round(w)) + 'px';
    entry.handle.style.height = Math.max(1, Math.round(h)) + 'px';
    return true;
  } catch (_) { return false; }
}
")]
extern "C" {
    fn nv_old_probe_caps() -> u32;
    fn nv_old_set_bounds(instance_id: u32, surface_id: u32, x: f32, y: f32, w: f32, h: f32) -> bool;
}

/// `n` `capabilities()` through `WebAppScene` and the generated glue (struct read of cached caps).
#[wasm_bindgen]
pub fn caps_glue_loop(n: u32) -> u32 {
    let s = scene();
    (0..n).filter(|_| s.capabilities().is_ok_and(|c| c.supports_multi_surface)).count() as u32
}

/// `n` capability probes through the replaced `inline_js` (feature detection on every call).
#[wasm_bindgen]
pub fn caps_inline_loop(n: u32) -> u32 {
    (0..n).filter(|_| nv_old_probe_caps() & 1 != 0).count() as u32
}

/// `n` `set_surface_bounds` of a popover through `WebAppScene` (validation, window manager, glue).
#[wasm_bindgen]
pub fn bounds_scene_loop(n: u32, id: u32) -> u32 {
    let s = scene();
    (0..n).filter(|i| s.set_surface_bounds(sid(id), ScreenRect::new(*i as f32 % 50.0, 5.0, 200.0, 120.0)).is_ok()).count() as u32
}

/// `n` popover bounds updates through the generated glue alone.
#[wasm_bindgen]
pub fn bounds_glue_loop(n: u32, id: u32) -> u32 {
    use nativeview_app_scene::spec::AppSceneBackend as _;
    let host = nativeview_app_scene_web::WebAppSceneHost;
    (0..n).filter(|i| host.set_surface_bounds(id, ScreenRect::new(*i as f32 % 50.0, 5.0, 200.0, 120.0)).is_ok()).count() as u32
}

/// `n` popover bounds updates through the replaced `inline_js`.
#[wasm_bindgen]
pub fn bounds_inline_loop(n: u32, id: u32) -> u32 {
    (0..n).filter(|i| nv_old_set_bounds(1, id, *i as f32 % 50.0, 5.0, 200.0, 120.0)).count() as u32
}
