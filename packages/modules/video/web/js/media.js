// @ts-check
/**
 * Pure media URI/parameter policy validation and `HTMLVideoElement` metric helpers for
 * `packages/modules/video/web/js/host.js`.
 */

import { NvVideoPolicy } from './nv_video_policy.generated.js';

export const MIN_PLAYBACK_RATE = NvVideoPolicy.videoMinPlaybackRateTenThousandths / 10_000;
export const MAX_PLAYBACK_RATE = NvVideoPolicy.videoMaxPlaybackRateTenThousandths / 10_000;

const MAX_U64_AS_F64 = 18446744073709549568;
const U64_MAX = 0xffff_ffff_ffff_ffffn;

/** @param {string} s */
export function stripLeadingSpaces(s) {
  let i = 0;
  while (i < s.length && s.charCodeAt(i) === 0x20) i += 1;
  return i === 0 ? s : s.slice(i);
}

/** @param {string} rest */
function hasValidAuthority(rest) {
  const slash = rest.search(/[/?#]/);
  const auth = slash === -1 ? rest : rest.slice(0, slash);
  return auth.length > 0;
}

/**
 * Mirrors `nativeview_video::policy::validate_media_uri(..., MediaUriSchemePolicy::Web)`.
 * @param {string} uri
 * @param {(s: string) => number} utf8ByteLen
 * @returns {string | null}
 */
export function validateMediaUri(uri, utf8ByteLen) {
  if (uri.length === 0 || utf8ByteLen(uri) > NvVideoPolicy.videoMaxUriBytes) return null;
  const trimmed = stripLeadingSpaces(uri);
  if (trimmed.length === 0) return null;
  for (let i = 0; i < trimmed.length; i += 1) {
    const c = trimmed.charCodeAt(i);
    if (c <= 0x20 || c === 0x7f) return null;
  }
  const lower = trimmed.toLowerCase();
  if (lower.startsWith('https://') && trimmed.length > 8) {
    return hasValidAuthority(trimmed.slice(8)) ? trimmed : null;
  }
  if (lower.startsWith('http://') && trimmed.length > 7) {
    return hasValidAuthority(trimmed.slice(7)) ? trimmed : null;
  }
  if (lower.startsWith('file://') && trimmed.length > 7) return trimmed;
  if (lower.startsWith('blob:') && trimmed.length > 5) return trimmed;
  // `/path` on the page's own origin; `//host` and `/\host` name another one.
  if (/^\/[^/\\]/.test(trimmed)) return trimmed;
  return null;
}

/**
 * @param {number} sec
 * @returns {bigint}
 */
export function secondsToMs(sec) {
  if (!Number.isFinite(sec) || sec <= 0) return 0n;
  const ms = sec * 1000;
  if (!Number.isFinite(ms) || ms >= MAX_U64_AS_F64) return U64_MAX;
  return BigInt(Math.trunc(ms));
}

/** @param {HTMLVideoElement} el */
export function readElementMetrics(el) {
  const posMs = secondsToMs(el.currentTime);
  const durMs = secondsToMs(el.duration);
  let bufMs = 0n;
  const ranges = el.buffered;
  if (ranges && ranges.length > 0) {
    try {
      bufMs = secondsToMs(ranges.end(ranges.length - 1));
    } catch {
      bufMs = 0n;
    }
  }
  return {
    posMs,
    durMs,
    bufMs,
    width: el.videoWidth >>> 0,
    height: el.videoHeight >>> 0,
  };
}

/**
 * @param {unknown} err
 * @returns {{ name: string | null, message: string }}
 */
export function formatPlayError(err) {
  if (typeof err === 'string') return { name: null, message: err };
  const obj = /** @type {{ name?: unknown, message?: unknown } | null} */ (
    err && typeof err === 'object' ? err : null
  );
  const name = typeof obj?.name === 'string' && obj.name.length > 0 ? obj.name : null;
  const msg = typeof obj?.message === 'string' && obj.message.length > 0 ? obj.message : null;
  if (name && msg) return { name, message: `${name}: ${msg}` };
  if (name) return { name, message: name };
  if (msg) return { name: null, message: msg };
  return { name: null, message: 'HTMLMediaElement.play() rejected' };
}

/**
 * Captures current playback position, duration, buffered, and natural dimensions from `el`
 * without clobbering existing known metadata with zeros.
 * @param {HTMLVideoElement} el
 * @param {{ positionMs: bigint, durationMs: bigint, bufferedMs: bigint, videoWidth: number, videoHeight: number }} snapshot
 */
export function captureElementMetricsIntoSnapshot(el, snapshot) {
  const m = readElementMetrics(el);
  snapshot.positionMs = m.posMs;
  if (m.durMs > 0n) snapshot.durationMs = m.durMs;
  if (m.bufMs > 0n) snapshot.bufferedMs = m.bufMs;
  if (m.width > 0) snapshot.videoWidth = m.width;
  if (m.height > 0) snapshot.videoHeight = m.height;
}

/**
 * Syncs live metrics from `el` into `snapshot` on `playbackState()` polls. Before metadata loads
 * (`el.readyState < 1`, e.g. right after detached background transfer), preserves previously
 * captured `durationMs`/`bufferedMs`/`videoWidth`/`videoHeight` instead of zeroing them.
 * @param {HTMLVideoElement} el
 * @param {{ positionMs: bigint, durationMs: bigint, bufferedMs: bigint, videoWidth: number, videoHeight: number }} snapshot
 */
export function syncElementMetricsIntoSnapshot(el, snapshot) {
  if (el.readyState < 1) {
    captureElementMetricsIntoSnapshot(el, snapshot);
    return;
  }
  const m = readElementMetrics(el);
  Object.assign(snapshot, {
    positionMs: m.posMs,
    durationMs: m.durMs,
    bufferedMs: m.bufMs,
    videoWidth: m.width,
    videoHeight: m.height,
  });
}

/**
 * Clears stale media source & active-PiP state from `el` and resets its media pipeline.
 * @param {HTMLVideoElement} el
 */
export function clearElementMedia(el) {
  el.removeAttribute('data-nv-video-pip-active');
  if (el.getAttribute('src') !== null) {
    el.removeAttribute('src');
    el.load();
  }
}

/**
 * Creates a freshly owned detached `<video>` element configured to continue background-audio
 * playback at `snapshot.positionMs` when the session's previous DOM element is reassigned.
 * @param {Document | null} doc
 * @param {string} sourceUri
 * @param {{ muted: boolean, looping: boolean, volume: number, playbackRate: number, positionMs: bigint }} snapshot
 * @returns {HTMLVideoElement | null}
 */
export function createDetachedVideoElement(doc, sourceUri, snapshot) {
  if (!doc || typeof doc.createElement !== 'function' || typeof HTMLVideoElement === 'undefined') {
    return null;
  }
  const el = doc.createElement('video');
  if (!(el instanceof HTMLVideoElement)) return null;
  el.src = sourceUri;
  el.muted = snapshot.muted;
  el.loop = snapshot.looping;
  el.volume = snapshot.volume;
  el.playbackRate = snapshot.playbackRate;
  if (snapshot.positionMs > 0n) el.currentTime = Number(snapshot.positionMs) / 1000;
  return el;
}

/**
 * @typedef {{
 *   pipRequestGen: number,
 *   pipInFlight: boolean,
 *   pipInFlightTarget: boolean,
 *   pipPendingMetaGen: number,
 *   pipBindingToken: number,
 *   lastPipHandledWant: boolean,
 *   lastPipHandledGen: number,
 * }} PipSessionState
 */

/**
 * Reconciles desired `data-nv-video-pip` / `data-nv-video-pip-gen` attributes on `el` with browser
 * Picture-in-Picture state, fencing async promise rejections by `(pipBindingToken, pipRequestGen)`.
 * @param {Document | null} doc
 * @param {HTMLVideoElement} el
 * @param {number} sid
 * @param {PipSessionState | undefined} s
 * @param {string} pipAttr
 * @param {string} pipGenAttr
 * @param {(el: HTMLVideoElement, sid: number, active: boolean, rejected: boolean, requestGen: number) => void} emitPipChanged
 */
export function syncVideoElementPip(doc, el, sid, s, pipAttr, pipGenAttr, emitPipChanged) {
  const want = el.getAttribute(pipAttr) === '1';
  const rawGen = Number(el.getAttribute(pipGenAttr));
  const attrGen = Number.isFinite(rawGen) && rawGen > 0 ? (rawGen >>> 0) : 0;
  const isActive = Boolean(doc && doc.pictureInPictureElement === el);
  const sameReq = Boolean(s && s.lastPipHandledWant === want && s.lastPipHandledGen === attrGen);
  if (sameReq && (want ? (s?.pipInFlight || isActive || (s?.pipPendingMetaGen === attrGen && attrGen !== 0)) : !isActive)) return;
  if (!doc || !doc.pictureInPictureEnabled) {
    if (s) { s.lastPipHandledWant = want; s.lastPipHandledGen = attrGen; s.pipInFlight = false; s.pipPendingMetaGen = 0; }
    if (want) emitPipChanged(el, sid, false, true, attrGen);
    else if (attrGen !== 0) emitPipChanged(el, sid, false, false, attrGen);
    return;
  }
  if (want) {
    if (isActive) {
      if (s) { s.lastPipHandledWant = true; s.lastPipHandledGen = attrGen; s.pipInFlight = false; s.pipPendingMetaGen = 0; }
      if (attrGen !== 0) emitPipChanged(el, sid, true, false, attrGen);
      return;
    }
    if (typeof el.requestPictureInPicture !== 'function' || el.error != null) {
      if (s) { s.lastPipHandledWant = true; s.lastPipHandledGen = attrGen; s.pipInFlight = false; s.pipPendingMetaGen = 0; }
      emitPipChanged(el, sid, false, true, attrGen);
      return;
    }
    if (el.readyState < 1) {
      if (s) { s.lastPipHandledWant = true; s.lastPipHandledGen = attrGen; s.pipPendingMetaGen = attrGen; }
      return;
    }
    const token = s ? s.pipBindingToken : 0;
    if (s) {
      if (s.pipInFlight && s.pipInFlightTarget && s.pipRequestGen === attrGen) return;
      s.pipRequestGen = attrGen; s.pipInFlight = true; s.pipInFlightTarget = true; s.pipPendingMetaGen = 0;
      s.lastPipHandledWant = true; s.lastPipHandledGen = attrGen;
    }
    const onReject = () => {
      if (s && (s.pipBindingToken !== token || !s.pipInFlight || !s.pipInFlightTarget || s.pipRequestGen !== attrGen)) return;
      if (s) { s.pipInFlight = false; s.pipRequestGen = 0; }
      if (doc.pictureInPictureElement !== el) { el.removeAttribute('data-nv-video-pip-active'); emitPipChanged(el, sid, false, true, attrGen); }
    };
    try { const p = el.requestPictureInPicture(); if (p && typeof p.catch === 'function') p.catch(onReject); }
    catch { onReject(); }
  } else if (isActive) {
    const token = s ? s.pipBindingToken : 0;
    if (s) {
      if (s.pipInFlight && !s.pipInFlightTarget && s.pipRequestGen === attrGen) return;
      s.pipRequestGen = attrGen; s.pipInFlight = true; s.pipInFlightTarget = false; s.pipPendingMetaGen = 0;
      s.lastPipHandledWant = false; s.lastPipHandledGen = attrGen;
    }
    const onExitFail = () => {
      if (s && (s.pipBindingToken !== token || !s.pipInFlight || s.pipInFlightTarget || s.pipRequestGen !== attrGen)) return;
      if (s) { s.pipInFlight = false; s.pipRequestGen = 0; }
      if (doc.pictureInPictureElement === el) emitPipChanged(el, sid, true, true, attrGen);
    };
    if (typeof doc.exitPictureInPicture !== 'function') { onExitFail(); return; }
    try { const p = doc.exitPictureInPicture(); if (p && typeof p.catch === 'function') p.catch(onExitFail); }
    catch { onExitFail(); }
  } else {
    if (s) { s.lastPipHandledWant = false; s.lastPipHandledGen = attrGen; s.pipPendingMetaGen = 0; }
    if (attrGen !== 0) emitPipChanged(el, sid, false, false, attrGen);
  }
}

/**
 * Returns `true` when a session is actively playing or buffering with live playback intent.
 * State constants: `3` = Playing, `5` = Buffering.
 * @param {number} state
 * @param {boolean} wantPlay
 * @param {HTMLVideoElement | null | undefined} el
 */
export function isSessionPlaybackActive(state, wantPlay, el) {
  return state === 3 || (state === 5 && (el?.paused === false || wantPlay));
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
