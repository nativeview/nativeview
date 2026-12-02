//! Live `wasm32` browser JS bindings for [`crate::driver::WebSceneDriver`].

use std::sync::Once;

use nve_abi::SurfaceId;
use nve_app_scene::{DisplayInfo, ScreenRect, Size2f, SurfaceRole};
use nve_host_services::ServiceError;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;

use crate::driver::{
    clamp_extension_popup_size, display_info_from_web_metrics, parse_navigator_badge_count,
    WebEnvironmentCaps, WebSceneDriver,
};

#[wasm_bindgen(inline_js = "
let nveNativeCloseCallback = null;

export function nve_web_app_scene_set_close_callback(cb) {
  nveNativeCloseCallback = cb;
}

function nveNotifyNativeClose(instance_id, surface_id, dismissed_outside) {
  try {
    if (typeof nveNativeCloseCallback === 'function') {
      nveNativeCloseCallback(instance_id >>> 0, surface_id >>> 0, !!dismissed_outside);
    }
  } catch (_) {}
}

function nveSceneMap() {
  if (typeof window === 'undefined') return null;
  if (!window.__nveAppSceneHandles) window.__nveAppSceneHandles = new Map();
  return window.__nveAppSceneHandles;
}

function nveKey(instance_id, surface_id) {
  return (instance_id >>> 0) + ':' + (surface_id >>> 0);
}

function nveExtAction() {
  try {
    if (typeof chrome !== 'undefined' && chrome && chrome.action && typeof chrome.action.setBadgeText === 'function') {
      return chrome.action;
    }
    if (typeof browser !== 'undefined' && browser && browser.action && typeof browser.action.setBadgeText === 'function') {
      return browser.action;
    }
  } catch (_) {}
  return null;
}

export function nve_web_app_scene_probe_caps() {
  try {
    if (typeof window === 'undefined' || typeof document === 'undefined') return 0;
    let bits = 1; // WEB_CAP_BROWSER
    const action = nveExtAction();
    if (action) bits |= 2; // WEB_CAP_EXTENSION_ACTION
    const proto = (window.location && window.location.protocol) || '';
    const isExtOrigin = proto === 'chrome-extension:' || proto === 'moz-extension:' || proto === 'safari-web-extension:';
    const hasRuntime =
      (typeof chrome !== 'undefined' && chrome && chrome.runtime) ||
      (typeof browser !== 'undefined' && browser && browser.runtime);
    if (isExtOrigin && (action || hasRuntime)) {
      bits |= 4; // WEB_CAP_EXTENSION_POPUP
    }
    if (window.documentPictureInPicture && typeof window.documentPictureInPicture.requestWindow === 'function') {
      bits |= 8; // WEB_CAP_DOCUMENT_PIP
    }
    if (typeof navigator !== 'undefined' && typeof navigator.setAppBadge === 'function') {
      bits |= 16; // WEB_CAP_NAVIGATOR_BADGE
    }
    if (typeof HTMLElement !== 'undefined' && HTMLElement.prototype && typeof HTMLElement.prototype.showPopover === 'function') {
      bits |= 32; // WEB_CAP_POPOVER_API
    }
    if (typeof CSS !== 'undefined' && typeof CSS.supports === 'function' &&
        (CSS.supports('backdrop-filter', 'blur(1px)') || CSS.supports('-webkit-backdrop-filter', 'blur(1px)'))) {
      bits |= 64; // WEB_CAP_BACKDROP_FILTER
    }
    return bits >>> 0;
  } catch (_) {
    return 0;
  }
}

export function nve_web_app_scene_set_badge(has_label, label, has_numeric_count, numeric_count) {
  try {
    const action = nveExtAction();
    if (action) {
      const res = action.setBadgeText({ text: has_label ? String(label) : '' });
      if (res && typeof res.catch === 'function') res.catch(() => {});
      return 0;
    }
    if (typeof navigator !== 'undefined' && typeof navigator.setAppBadge === 'function') {
      if (!has_label) {
        if (typeof navigator.clearAppBadge === 'function') {
          const r = navigator.clearAppBadge();
          if (r && typeof r.catch === 'function') r.catch(() => {});
        }
        return 0;
      }
      const r = has_numeric_count
        ? navigator.setAppBadge(numeric_count)
        : navigator.setAppBadge();
      if (r && typeof r.catch === 'function') r.catch(() => {});
      return 0;
    }
    return -2;
  } catch (_) {
    return -1;
  }
}

export function nve_web_app_scene_resize_extension_popup(w, h) {
  try {
    if (typeof document === 'undefined' || !document.documentElement) return false;
    const cw = Math.max(1, Math.min(800, Math.round(w)));
    const ch = Math.max(1, Math.min(600, Math.round(h)));
    document.documentElement.style.width = cw + 'px';
    document.documentElement.style.height = ch + 'px';
    if (document.body) {
      document.body.style.width = cw + 'px';
      document.body.style.height = ch + 'px';
      document.body.style.margin = '0';
    }
    return true;
  } catch (_) {
    return false;
  }
}

export function nve_web_app_scene_open_secondary(instance_id, surface_id, title, w, h) {
  try {
    if (typeof window === 'undefined' || typeof window.open !== 'function') return -2;
    const cw = Math.max(1, Math.round(w));
    const ch = Math.max(1, Math.round(h));
    const target = 'nve-surface-' + (instance_id >>> 0) + '-' + (surface_id >>> 0);
    const features = 'popup=yes,width=' + cw + ',height=' + ch + ',resizable=yes,scrollbars=yes';
    const popup = window.open('', target, features);
    if (!popup) return -3; // popup blocked
    try {
      if (popup.document) {
        popup.document.title = title;
        const rootId = 'nve-popup-root-' + (instance_id >>> 0) + '-' + (surface_id >>> 0);
        if (!popup.document.getElementById(rootId) && popup.document.body) {
          const div = popup.document.createElement('div');
          div.id = rootId;
          popup.document.body.appendChild(div);
        }
      }
    } catch (_) {}
    const map = nveSceneMap();
    const key = nveKey(instance_id, surface_id);
    if (map) {
      const entry = { kind: 'window', handle: popup, closed: false };
      map.set(key, entry);
      try {
        popup.addEventListener('beforeunload', () => {
          if (map.get(key) === entry) {
            map.delete(key);
            entry.closed = true;
            nveNotifyNativeClose(instance_id, surface_id, false);
          }
        }, { once: true });
      } catch (_) {}
    }
    return 0;
  } catch (_) {
    return -1;
  }
}

export function nve_web_app_scene_open_pip(instance_id, surface_id, title, w, h) {
  try {
    if (typeof window === 'undefined' || !window.documentPictureInPicture ||
        typeof window.documentPictureInPicture.requestWindow !== 'function') {
      return -2;
    }
    const cw = Math.max(1, Math.round(w));
    const ch = Math.max(1, Math.round(h));
    const map = nveSceneMap();
    const key = nveKey(instance_id, surface_id);
    const pending = { kind: 'pip', handle: null, closed: false };
    if (map) map.set(key, pending);
    const promise = window.documentPictureInPicture.requestWindow({ width: cw, height: ch });
    if (promise && typeof promise.then === 'function') {
      promise.then((pipWin) => {
        if (pending.closed || (map && map.get(key) !== pending)) {
          try { pipWin.close(); } catch (_) {}
          return;
        }
        pending.handle = pipWin;
        try {
          if (pipWin.document) {
            pipWin.document.title = title;
            const rootId = 'nve-pip-root-' + (instance_id >>> 0) + '-' + (surface_id >>> 0);
            if (!pipWin.document.getElementById(rootId) && pipWin.document.body) {
              const div = pipWin.document.createElement('div');
              div.id = rootId;
              pipWin.document.body.appendChild(div);
            }
          }
          pipWin.addEventListener('pagehide', () => {
            if (map && map.get(key) === pending) {
              map.delete(key);
              pending.closed = true;
              nveNotifyNativeClose(instance_id, surface_id, false);
            }
          }, { once: true });
        } catch (_) {}
      }).catch(() => {
        if (map && map.get(key) === pending) {
          map.delete(key);
          pending.closed = true;
          nveNotifyNativeClose(instance_id, surface_id, false);
        }
      });
    }
    return 0;
  } catch (_) {
    return -1;
  }
}

export function nve_web_app_scene_open_popover(instance_id, surface_id, x, y, w, h, transient) {
  try {
    if (typeof document === 'undefined' || !document.body) return -2;
    const map = nveSceneMap();
    const key = nveKey(instance_id, surface_id);
    const id = 'nve-flyout-root-' + (instance_id >>> 0) + '-' + (surface_id >>> 0);
    let el = document.getElementById(id);
    if (el && el.parentNode) {
      el.parentNode.removeChild(el);
    }
    el = document.createElement('div');
    el.id = id;
    el.setAttribute('data-nve-app-scene-instance', String(instance_id >>> 0));
    el.setAttribute('data-nve-app-scene-flyout', String(surface_id >>> 0));
    el.setAttribute('popover', transient ? 'auto' : 'manual');
    el.style.position = 'fixed';
    el.style.margin = '0';
    el.style.left = Math.round(x) + 'px';
    el.style.top = Math.round(y) + 'px';
    el.style.width = Math.max(1, Math.round(w)) + 'px';
    el.style.height = Math.max(1, Math.round(h)) + 'px';
    document.body.appendChild(el);
    const entry = { kind: 'popover', handle: el, closed: false };
    if (map) map.set(key, entry);
    if (transient) {
      try {
        el.addEventListener('toggle', (ev) => {
          if (ev && ev.newState === 'closed' && map && map.get(key) === entry) {
            map.delete(key);
            entry.closed = true;
            if (el.parentNode) el.parentNode.removeChild(el);
            nveNotifyNativeClose(instance_id, surface_id, true);
          }
        });
      } catch (_) {}
    }
    if (typeof el.showPopover === 'function') {
      try { el.showPopover(); } catch (_) {}
    }
    return 0;
  } catch (_) {
    return -1;
  }
}

function nveCloseEntry(entry) {
  if (!entry) return;
  entry.closed = true;
  if (entry.kind === 'window' || entry.kind === 'pip') {
    if (entry.handle && typeof entry.handle.close === 'function') entry.handle.close();
  } else if (entry.kind === 'popover' && entry.handle) {
    if (typeof entry.handle.hidePopover === 'function') {
      try { entry.handle.hidePopover(); } catch (_) {}
    }
    if (entry.handle.parentNode) entry.handle.parentNode.removeChild(entry.handle);
  }
}

export function nve_web_app_scene_close(instance_id, surface_id) {
  try {
    const map = nveSceneMap();
    if (!map) return;
    const key = nveKey(instance_id, surface_id);
    const entry = map.get(key);
    map.delete(key);
    nveCloseEntry(entry);
  } catch (_) {}
}

export function nve_web_app_scene_close_all(instance_id) {
  try {
    const map = nveSceneMap();
    if (!map) return;
    const prefix = (instance_id >>> 0) + ':';
    const keys = [];
    for (const k of map.keys()) {
      if (typeof k === 'string' && k.startsWith(prefix)) keys.push(k);
    }
    for (const k of keys) {
      const entry = map.get(k);
      map.delete(k);
      nveCloseEntry(entry);
    }
  } catch (_) {}
}

export function nve_web_app_scene_focus(instance_id, surface_id, is_primary) {
  try {
    const map = nveSceneMap();
    const entry = map ? map.get(nveKey(instance_id, surface_id)) : null;
    if (!entry || !entry.handle) {
      if (is_primary && typeof window !== 'undefined' && typeof window.focus === 'function') {
        window.focus();
        return true;
      }
      return is_primary;
    }
    if (typeof entry.handle.focus === 'function') entry.handle.focus();
    return true;
  } catch (_) {
    return false;
  }
}

export function nve_web_app_scene_set_title(instance_id, surface_id, is_primary, title) {
  try {
    if (is_primary) {
      if (typeof document !== 'undefined') {
        document.title = title;
        return true;
      }
      return false;
    }
    const map = nveSceneMap();
    const entry = map ? map.get(nveKey(instance_id, surface_id)) : null;
    if (entry && (entry.kind === 'window' || entry.kind === 'pip') && entry.handle && entry.handle.document) {
      entry.handle.document.title = title;
      return true;
    }
    return false;
  } catch (_) {
    return false;
  }
}

export function nve_web_app_scene_set_bounds(instance_id, surface_id, x, y, w, h) {
  try {
    const map = nveSceneMap();
    const entry = map ? map.get(nveKey(instance_id, surface_id)) : null;
    if (!entry || !entry.handle) return false;
    if (entry.kind === 'popover') {
      entry.handle.style.left = Math.round(x) + 'px';
      entry.handle.style.top = Math.round(y) + 'px';
      entry.handle.style.width = Math.max(1, Math.round(w)) + 'px';
      entry.handle.style.height = Math.max(1, Math.round(h)) + 'px';
      return true;
    }
    if (typeof entry.handle.resizeTo === 'function') {
      entry.handle.resizeTo(Math.max(1, Math.round(w)), Math.max(1, Math.round(h)));
      return true;
    }
    return false;
  } catch (_) {
    return false;
  }
}

export function nve_web_app_scene_read_display(out) {
  try {
    if (typeof window === 'undefined' || !window.screen || out.length < 11) return false;
    const s = window.screen;
    const vv = window.visualViewport || null;
    out[0] = Number(s.width) || 0;
    out[1] = Number(s.height) || 0;
    out[2] = Number(s.availLeft) || 0;
    out[3] = Number(s.availTop) || 0;
    out[4] = Number(s.availWidth) || 0;
    out[5] = Number(s.availHeight) || 0;
    out[6] = vv ? (Number(vv.offsetLeft) || 0) : 0;
    out[7] = vv ? (Number(vv.offsetTop) || 0) : 0;
    out[8] = vv ? (Number(vv.width) || 0) : 0;
    out[9] = vv ? (Number(vv.height) || 0) : 0;
    out[10] = Number(window.devicePixelRatio) || 1;
    return true;
  } catch (_) {
    return false;
  }
}
")]
extern "C" {
    fn nve_web_app_scene_set_close_callback(cb: &JsValue);
    fn nve_web_app_scene_probe_caps() -> u32;
    fn nve_web_app_scene_set_badge(
        has_label: bool,
        label: &str,
        has_numeric_count: bool,
        numeric_count: f64,
    ) -> i32;
    fn nve_web_app_scene_resize_extension_popup(w: f32, h: f32) -> bool;
    fn nve_web_app_scene_open_secondary(
        instance_id: u32,
        surface_id: u32,
        title: &str,
        w: f32,
        h: f32,
    ) -> i32;
    fn nve_web_app_scene_open_pip(
        instance_id: u32,
        surface_id: u32,
        title: &str,
        w: f32,
        h: f32,
    ) -> i32;
    fn nve_web_app_scene_open_popover(
        instance_id: u32,
        surface_id: u32,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        transient: bool,
    ) -> i32;
    fn nve_web_app_scene_close(instance_id: u32, surface_id: u32);
    fn nve_web_app_scene_close_all(instance_id: u32);
    fn nve_web_app_scene_focus(instance_id: u32, surface_id: u32, is_primary: bool) -> bool;
    fn nve_web_app_scene_set_title(
        instance_id: u32,
        surface_id: u32,
        is_primary: bool,
        title: &str,
    ) -> bool;
    fn nve_web_app_scene_set_bounds(
        instance_id: u32,
        surface_id: u32,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) -> bool;
    fn nve_web_app_scene_read_display(out: &mut [f32]) -> bool;
}

static INIT_CLOSE_CALLBACK: Once = Once::new();

fn ensure_close_callback_installed() {
    INIT_CLOSE_CALLBACK.call_once(|| {
        let cb = Closure::<dyn Fn(u32, u32, bool)>::new(|instance_id, surface_id, dismissed| {
            crate::dispatch_native_surface_closed(instance_id, surface_id, dismissed);
        });
        nve_web_app_scene_set_close_callback(cb.as_ref());
        cb.forget();
    });
}

/// Live `wasm32` browser [`WebSceneDriver`] backed by Web, Extension, and Document PiP APIs,
/// strictly scoped to one `WebAppScene` instance ID (`[INV:web-multi-surface-isolation]`).
#[derive(Debug, Clone, Copy)]
pub struct BrowserSceneDriver {
    instance_id: u32,
}

impl BrowserSceneDriver {
    #[must_use]
    pub fn new(instance_id: u32) -> Self {
        ensure_close_callback_installed();
        Self { instance_id }
    }
}

impl WebSceneDriver for BrowserSceneDriver {
    #[inline]
    fn environment_caps(&self) -> WebEnvironmentCaps {
        WebEnvironmentCaps::from_bits(nve_web_app_scene_probe_caps())
    }

    fn set_badge(&self, label: Option<&str>) -> Result<(), ServiceError> {
        let rc = match label {
            Some(text) => match parse_navigator_badge_count(text) {
                Some(count) => nve_web_app_scene_set_badge(true, text, true, count as f64),
                None => nve_web_app_scene_set_badge(true, text, false, 0.0),
            },
            None => nve_web_app_scene_set_badge(false, "", false, 0.0),
        };
        match rc {
            0 => Ok(()),
            -2 => Err(ServiceError::Unsupported),
            _ => Err(ServiceError::InternalError("browser badge update failed".to_owned())),
        }
    }

    fn apply_extension_popup_size(&self, width: f32, height: f32) -> Result<Size2f, ServiceError> {
        let clamped = clamp_extension_popup_size(width, height, None, None);
        if nve_web_app_scene_resize_extension_popup(clamped.width, clamped.height) {
            Ok(clamped)
        } else {
            Err(ServiceError::Unsupported)
        }
    }

    fn open_secondary_window(
        &self,
        surface_id: SurfaceId,
        title: &str,
        width: f32,
        height: f32,
    ) -> Result<(), ServiceError> {
        match nve_web_app_scene_open_secondary(
            self.instance_id,
            surface_id.raw(),
            title,
            width,
            height,
        ) {
            0 => Ok(()),
            -2 => Err(ServiceError::Unsupported),
            -3 => Err(ServiceError::PermissionDenied),
            _ => Err(ServiceError::InternalError("window.open failed".to_owned())),
        }
    }

    fn open_document_pip(
        &self,
        surface_id: SurfaceId,
        title: &str,
        width: f32,
        height: f32,
    ) -> Result<(), ServiceError> {
        match nve_web_app_scene_open_pip(self.instance_id, surface_id.raw(), title, width, height) {
            0 => Ok(()),
            -2 => Err(ServiceError::Unsupported),
            _ => Err(ServiceError::InternalError(
                "documentPictureInPicture.requestWindow failed".to_owned(),
            )),
        }
    }

    fn open_dom_popover(
        &self,
        surface_id: SurfaceId,
        bounds: ScreenRect,
        transient: bool,
    ) -> Result<(), ServiceError> {
        match nve_web_app_scene_open_popover(
            self.instance_id,
            surface_id.raw(),
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
            transient,
        ) {
            0 => Ok(()),
            -2 => Err(ServiceError::Unsupported),
            _ => Err(ServiceError::InternalError("DOM popover open failed".to_owned())),
        }
    }

    fn close_surface(&self, surface_id: SurfaceId, _role: SurfaceRole) {
        nve_web_app_scene_close(self.instance_id, surface_id.raw());
    }

    fn close_all(&self) {
        nve_web_app_scene_close_all(self.instance_id);
    }

    fn focus_surface(&self, surface_id: SurfaceId, role: SurfaceRole) -> Result<(), ServiceError> {
        if nve_web_app_scene_focus(self.instance_id, surface_id.raw(), role == SurfaceRole::Primary)
        {
            Ok(())
        } else {
            Err(ServiceError::Unsupported)
        }
    }

    fn set_surface_title(
        &self,
        surface_id: SurfaceId,
        role: SurfaceRole,
        title: &str,
    ) -> Result<(), ServiceError> {
        if nve_web_app_scene_set_title(
            self.instance_id,
            surface_id.raw(),
            role == SurfaceRole::Primary,
            title,
        ) {
            Ok(())
        } else {
            Err(ServiceError::Unsupported)
        }
    }

    fn set_surface_bounds(
        &self,
        surface_id: SurfaceId,
        _role: SurfaceRole,
        bounds: ScreenRect,
    ) -> Result<ScreenRect, ServiceError> {
        if !nve_web_app_scene_set_bounds(
            self.instance_id,
            surface_id.raw(),
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
        ) {
            return Err(ServiceError::Unsupported);
        }
        Ok(bounds)
    }

    fn list_displays(&self) -> Result<Vec<DisplayInfo>, ServiceError> {
        let mut metrics = [0.0f32; 11];
        if !nve_web_app_scene_read_display(&mut metrics) {
            return Err(ServiceError::Unsupported);
        }
        Ok(vec![display_info_from_web_metrics(
            metrics[0],
            metrics[1],
            metrics[2],
            metrics[3],
            metrics[4],
            metrics[5],
            metrics[6],
            metrics[7],
            metrics[8],
            metrics[9],
            metrics[10],
        )])
    }
}
