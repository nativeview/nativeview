// @ts-check
/**
 * `MediaStreamTrack.applyConstraints` camera controls of the browser camera host: zoom, torch,
 * focus / exposure points, manual exposure, white balance, 3A locks and the `requestAnimationFrame`
 * zoom ramp. Arguments arrive validated and clamped by the Rust pre-call hooks
 * (`nativeview_camera_web::hooks`); this file maps them onto the track's advertised capabilities.
 */

/** @typedef {import('./session.js').Session} Session */
/** @typedef {import('./session.js').Status} Status */

/**
 * Image-capture constraints Chromium exposes on camera tracks (Media Capture Image spec), absent
 * from the DOM lib's `MediaTrackCapabilities`.
 * @typedef {{ min?: number, max?: number, step?: number }} Range
 * @typedef {{ zoom?: Range, torch?: boolean, exposureCompensation?: Range, iso?: Range,
 *   exposureTime?: Range, colorTemperature?: Range, pointsOfInterest?: unknown,
 *   focusMode?: string[], exposureMode?: string[], whiteBalanceMode?: string[] }} CameraCaps
 */

/**
 * @param {number} v
 * @param {number} lo
 * @param {number} hi
 */
const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));

/**
 * @param {Range | undefined} r
 * @returns {r is Required<Range>}
 */
const hasRange = (r) => Boolean(r && Number.isFinite(r.min) && Number.isFinite(r.max) && /** @type {number} */ (r.max) >= /** @type {number} */ (r.min));

/** @param {MediaStreamTrack} vt */
const capsOf = (vt) => /** @type {CameraCaps} */ (vt.getCapabilities?.() ?? {});

const now = () => (typeof performance !== 'undefined' ? performance.now() : Date.now());

/**
 * Applies `adv` as an advanced constraint set; the browser settles it asynchronously and a
 * rejection (an unsupported value on this device) leaves the previous setting.
 * @param {MediaStreamTrack} vt
 * @param {Record<string, unknown>} adv
 */
function applyAdvanced(vt, adv) {
  vt.applyConstraints({ advanced: [/** @type {MediaTrackConstraintSet} */ (adv)] }).catch(() => {});
}

/** @param {Session} s */
export function cancelZoomRamp(s) {
  const cancel = s.zoomRampCancel;
  s.zoomRampCancel = null;
  cancel?.();
}

/**
 * The control target: the session's live video track with `applyConstraints`.
 * @param {Session} s
 * @param {Status} status
 */
function track(s, status) {
  const vt = s.videoTrack;
  if (!vt) throw status.fail(status.NotFound, 'session has no video track');
  if (typeof vt.applyConstraints !== 'function') throw status.fail(status.Unsupported, 'applyConstraints unavailable');
  return vt;
}

/**
 * @param {Session} s
 * @param {Status} status
 * @param {number} zoom
 */
export function setZoom(s, status, zoom) {
  const vt = track(s, status);
  const caps = capsOf(vt);
  if (!hasRange(caps.zoom)) throw status.fail(status.Unsupported, 'zoom unsupported');
  cancelZoomRamp(s);
  applyAdvanced(vt, { zoom: clamp(zoom, caps.zoom.min, caps.zoom.max) });
}

/**
 * @param {Session} s
 * @param {Status} status
 * @param {boolean} on
 */
export function setTorch(s, status, on) {
  const vt = track(s, status);
  if (!capsOf(vt).torch) throw status.fail(status.Unsupported, 'torch unsupported');
  applyAdvanced(vt, { torch: on });
}

/**
 * @param {Session} s
 * @param {Status} status
 * @param {number} x
 * @param {number} y
 */
export function focusPoint(s, status, x, y) {
  const vt = track(s, status);
  const caps = capsOf(vt);
  if (caps.pointsOfInterest) applyAdvanced(vt, { pointsOfInterest: [{ x, y }] });
  else if (caps.focusMode?.includes('single-shot')) applyAdvanced(vt, { focusMode: 'single-shot' });
  else throw status.fail(status.Unsupported, 'focus point unsupported');
}

/**
 * @param {Session} s
 * @param {Status} status
 * @param {number} ev
 */
export function setExposureBias(s, status, ev) {
  const vt = track(s, status);
  const r = capsOf(vt).exposureCompensation;
  if (!hasRange(r)) throw status.fail(status.Unsupported, 'exposure compensation unsupported');
  applyAdvanced(vt, { exposureCompensation: clamp(ev, r.min, r.max) });
}

/**
 * @param {Session} s
 * @param {Status} status
 * @param {number} iso
 * @param {number} exposureTime100us `exposureTime` unit of the Media Capture Image spec.
 */
export function setManualExposure(s, status, iso, exposureTime100us) {
  const vt = track(s, status);
  const caps = capsOf(vt);
  /** @type {Record<string, unknown>} */
  const adv = {};
  if (caps.exposureMode?.includes('manual')) adv.exposureMode = 'manual';
  if (hasRange(caps.iso)) adv.iso = clamp(iso, caps.iso.min, caps.iso.max);
  if (hasRange(caps.exposureTime)) adv.exposureTime = clamp(exposureTime100us, caps.exposureTime.min, caps.exposureTime.max);
  if (!('iso' in adv) && !('exposureTime' in adv)) throw status.fail(status.Unsupported, 'manual exposure unsupported');
  applyAdvanced(vt, adv);
}

/**
 * @param {Session} s
 * @param {Status} status
 * @param {number} mode `CameraWhiteBalanceMode`
 * @param {number} temperatureK
 */
export function setWhiteBalance(s, status, mode, temperatureK) {
  const vt = track(s, status);
  const caps = capsOf(vt);
  const modes = caps.whiteBalanceMode ?? [];
  /** @type {Record<string, unknown>} */
  const adv = {};
  if (mode === WhiteBalance.Auto) {
    if (!modes.includes('continuous')) throw status.fail(status.Unsupported, 'auto white balance unsupported');
    adv.whiteBalanceMode = 'continuous';
  } else if (mode === WhiteBalance.Locked) {
    const locked = ['manual', 'single-shot'].find((m) => modes.includes(m));
    if (!locked) throw status.fail(status.Unsupported, 'white balance lock unsupported');
    adv.whiteBalanceMode = locked;
  } else {
    if (modes.includes('manual')) adv.whiteBalanceMode = 'manual';
    if (hasRange(caps.colorTemperature)) adv.colorTemperature = clamp(temperatureK, caps.colorTemperature.min, caps.colorTemperature.max);
    if (Object.keys(adv).length === 0) throw status.fail(status.Unsupported, 'manual white balance unsupported');
  }
  applyAdvanced(vt, adv);
}

/** @type {typeof import('../ts/camera_hybrid.generated.ts').CameraWhiteBalanceMode} */
const WhiteBalance = { Auto: 0, Manual: 1, Locked: 2 };

/**
 * @param {Session} s
 * @param {Status} status
 * @param {boolean} lockAf
 * @param {boolean} lockAe
 * @param {boolean} lockAwb
 */
export function set3aLock(s, status, lockAf, lockAe, lockAwb) {
  const vt = track(s, status);
  const caps = capsOf(vt);
  /**
   * @param {string[] | undefined} modes
   * @param {boolean} locked
   */
  const pick = (modes, locked) =>
    (locked ? ['manual', 'single-shot'] : ['continuous']).find((m) => modes?.includes(m));
  /** @type {Record<string, unknown>} */
  const adv = {};
  const fm = pick(caps.focusMode, lockAf);
  const em = pick(caps.exposureMode, lockAe);
  const wm = pick(caps.whiteBalanceMode, lockAwb);
  if (fm) adv.focusMode = fm;
  if (em) adv.exposureMode = em;
  if (wm) adv.whiteBalanceMode = wm;
  if (Object.keys(adv).length === 0) throw status.fail(status.Unsupported, '3A locks unsupported');
  applyAdvanced(vt, adv);
}

/**
 * Ramps zoom toward `target` at `rate` powers of two per second, one `applyConstraints` per
 * animation frame (each waits for the previous one to settle). A new ramp, `setZoom`,
 * `cancelZoomRamp` or a track change cancels it.
 * @param {Session} s
 * @param {Status} status
 * @param {number} target
 * @param {number} rate already clamped to the camera policy's ramp-rate bounds by the Rust hook
 */
export function rampZoom(s, status, target, rate) {
  const vt = track(s, status);
  const caps = capsOf(vt);
  if (!hasRange(caps.zoom)) throw status.fail(status.Unsupported, 'zoom unsupported');
  const minZ = Math.max(1e-3, caps.zoom.min);
  const maxZ = Math.max(minZ, caps.zoom.max);
  const dst = clamp(target, minZ, maxZ);
  cancelZoomRamp(s);
  const settings = /** @type {{ zoom?: number }} */ (vt.getSettings?.() ?? {});
  let cur = Number.isFinite(settings.zoom) && /** @type {number} */ (settings.zoom) > 0 ? clamp(/** @type {number} */ (settings.zoom), minZ, maxZ) : minZ;
  if (Math.abs(dst - cur) < 1e-4) {
    applyAdvanced(vt, { zoom: dst });
    return;
  }
  const raf = typeof requestAnimationFrame === 'function';
  let cancelled = false;
  let handle = 0;
  let last = now();
  const cancel = () => {
    cancelled = true;
    if (handle) (raf ? cancelAnimationFrame : clearTimeout)(handle);
    handle = 0;
  };
  s.zoomRampCancel = cancel;
  const live = () => !cancelled && s.videoTrack === vt && vt.readyState !== 'ended';
  const finish = () => {
    if (s.zoomRampCancel === cancel) s.zoomRampCancel = null;
  };
  const schedule = () => {
    if (!live()) return finish();
    handle = raf ? requestAnimationFrame(step) : /** @type {number} */ (/** @type {unknown} */ (setTimeout(step, 16)));
  };
  const step = () => {
    handle = 0;
    if (!live()) return finish();
    const t = now();
    const dt = clamp((t - last) / 1000, 0.001, 0.25);
    last = t;
    const up = dst > cur;
    const next = cur * Math.pow(2, (up ? 1 : -1) * rate * dt);
    cur = (up ? next >= dst : next <= dst) ? dst : next;
    const done = Math.abs(dst - cur) <= 1e-4;
    const after = () => (done ? finish() : schedule());
    vt.applyConstraints({ advanced: [/** @type {MediaTrackConstraintSet} */ ({ zoom: cur })] }).then(after, after);
  };
  schedule();
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
