//! Browser `MediaStreamTrack.applyConstraints` & smooth zoom-ramp controls for `nativeview-camera-web`.
//!
//! Operates directly on the session entry object returned by `wasm_js::nv_web_cam_session_entry`
//! so `wasm_js.rs` stays focused on stream/preview/recording lifecycle and well below 650 lines.

use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = "
function cancelRamp(e) {
  if (e && typeof e.zoomRampCancel === 'function') {
    const fn = e.zoomRampCancel;
    e.zoomRampCancel = null;
    try { fn(); } catch (_) {}
  }
}

function clamp(v, lo, hi) {
  return Math.max(lo, Math.min(hi, v));
}

function hasFiniteRange(r) {
  return Boolean(r && Number.isFinite(r.min) && Number.isFinite(r.max) && r.max >= r.min);
}

function applyAdv(vt, adv) {
  const p = vt.applyConstraints({ advanced: [adv] });
  if (p?.catch) p.catch(() => {});
  return 0;
}

function startZoomRamp(e, vt, caps, target, rate) {
  if (!hasFiniteRange(caps.zoom)) return -2;
  const minZ = Math.max(1e-3, caps.zoom.min);
  const maxZ = Math.max(minZ, caps.zoom.max);
  const dst = clamp(target, minZ, maxZ);
  const clampedRate = clamp(rate, 0.1, 100.0);
  cancelRamp(e);
  const st = vt.getSettings ? (vt.getSettings() || {}) : {};
  let cur = (Number.isFinite(st.zoom) && st.zoom > 0) ? clamp(st.zoom, minZ, maxZ) : minZ;
  if (Math.abs(dst - cur) < 1e-4) return applyAdv(vt, { zoom: dst });
  let cancelled = false, handle = 0, useRaf = typeof requestAnimationFrame === 'function';
  let lastMs = typeof performance !== 'undefined' ? performance.now() : Date.now();
  const clear = () => {
    if (!handle) return;
    try { if (useRaf && typeof cancelAnimationFrame === 'function') cancelAnimationFrame(handle); else clearTimeout(handle); } catch (_) {}
    handle = 0;
  };
  const cancelFn = () => { cancelled = true; clear(); };
  e.zoomRampCancel = cancelFn;
  const finish = () => { if (e.zoomRampCancel === cancelFn) e.zoomRampCancel = null; };
  const schedule = () => {
    if (cancelled || e.videoTrack !== vt || vt.readyState === 'ended') { finish(); return; }
    handle = useRaf ? requestAnimationFrame(step) : setTimeout(step, 16);
  };
  const step = () => {
    handle = 0;
    if (cancelled || e.videoTrack !== vt || vt.readyState === 'ended') { finish(); return; }
    const now = typeof performance !== 'undefined' ? performance.now() : Date.now();
    const dt = Math.max(0.001, Math.min(0.25, (now - lastMs) / 1000));
    lastMs = now;
    const sign = dst > cur ? 1 : -1;
    const next = cur * Math.pow(2, sign * clampedRate * dt);
    cur = (sign > 0 ? next >= dst : next <= dst) ? dst : next;
    const clampedCur = clamp(cur, minZ, maxZ);
    const done = Math.abs(dst - clampedCur) <= 1e-4;
    let p;
    try { p = vt.applyConstraints({ advanced: [{ zoom: clampedCur }] }); } catch (_) { finish(); return; }
    const afterApply = () => {
      if (cancelled || done) { finish(); return; }
      schedule();
    };
    if (p && typeof p.then === 'function') p.then(afterApply, afterApply);
    else afterApply();
  };
  schedule();
  return 0;
}

export function nv_web_cam_apply_control_entry(e, kind, v1, v2, v3) {
  const vt = e && e.videoTrack ? e.videoTrack : null;
  if (!vt) return -5;
  if (kind === 6) { cancelRamp(e); return 0; }
  if (!vt.getCapabilities || !vt.applyConstraints) return -2;
  try {
    const caps = vt.getCapabilities() || {};
    if (kind === 1) {
      if (!hasFiniteRange(caps.zoom)) return -2;
      cancelRamp(e);
      return applyAdv(vt, { zoom: clamp(v1, caps.zoom.min, caps.zoom.max) });
    }
    if (kind === 2) {
      if (!caps.torch) return -2;
      return applyAdv(vt, { torch: v1 !== 0 });
    }
    if (kind === 3) {
      if (caps.pointsOfInterest) return applyAdv(vt, { pointsOfInterest: [{ x: v1, y: v2 }] });
      if (Array.isArray(caps.focusMode) && caps.focusMode.includes('single-shot')) return applyAdv(vt, { focusMode: 'single-shot' });
      return -2;
    }
    if (kind === 4) {
      if (!hasFiniteRange(caps.exposureCompensation)) return -2;
      return applyAdv(vt, { exposureCompensation: clamp(v1, caps.exposureCompensation.min, caps.exposureCompensation.max) });
    }
    if (kind === 5) return startZoomRamp(e, vt, caps, v1, v2);
    if (kind === 7) {
      const adv = {};
      const modes = Array.isArray(caps.exposureMode) ? caps.exposureMode : [];
      if (modes.includes('manual')) adv.exposureMode = 'manual';
      if (hasFiniteRange(caps.iso)) adv.iso = clamp(v1, caps.iso.min, caps.iso.max);
      if (hasFiniteRange(caps.exposureTime)) adv.exposureTime = clamp(v2, caps.exposureTime.min, caps.exposureTime.max);
      if (!('iso' in adv) && !('exposureTime' in adv)) return -2;
      return applyAdv(vt, adv);
    }
    if (kind === 8) {
      const adv = {};
      const modes = Array.isArray(caps.whiteBalanceMode) ? caps.whiteBalanceMode : [];
      const mode = Math.round(v1);
      if (mode === 0) {
        if (!modes.includes('continuous')) return -2;
        adv.whiteBalanceMode = 'continuous';
      } else if (mode === 2) {
        if (modes.includes('manual')) adv.whiteBalanceMode = 'manual';
        else if (modes.includes('single-shot')) adv.whiteBalanceMode = 'single-shot';
        else return -2;
      } else if (mode === 1) {
        if (modes.includes('manual')) adv.whiteBalanceMode = 'manual';
        if (hasFiniteRange(caps.colorTemperature)) adv.colorTemperature = clamp(v2, caps.colorTemperature.min, caps.colorTemperature.max);
        if (!('colorTemperature' in adv) && !('whiteBalanceMode' in adv)) return -2;
      } else return -4;
      void v3;
      return applyAdv(vt, adv);
    }
    if (kind === 9) {
      const mask = Math.round(v1);
      const adv = {};
      const pick = (arr, locked) => {
        if (!Array.isArray(arr)) return null;
        if (locked) return arr.includes('manual') ? 'manual' : (arr.includes('single-shot') ? 'single-shot' : null);
        return arr.includes('continuous') ? 'continuous' : null;
      };
      const fm = pick(caps.focusMode, (mask & 1) !== 0);
      const em = pick(caps.exposureMode, (mask & 2) !== 0);
      const wm = pick(caps.whiteBalanceMode, (mask & 4) !== 0);
      if (fm) adv.focusMode = fm;
      if (em) adv.exposureMode = em;
      if (wm) adv.whiteBalanceMode = wm;
      if (Object.keys(adv).length === 0) return -2;
      return applyAdv(vt, adv);
    }
    return -4;
  } catch (_) { return -2; }
}
")]
extern "C" {
    pub(crate) fn nv_web_cam_apply_control_entry(
        entry: &JsValue,
        kind: u32,
        v1: f64,
        v2: f64,
        v3: f64,
    ) -> i32;
}
