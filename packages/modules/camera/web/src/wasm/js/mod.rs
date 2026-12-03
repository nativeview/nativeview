//! Compact browser ES-module glue for `nve-camera-web` (`MediaDevices`, `<video>.srcObject`,
//! `MediaStreamTrackProcessor` / `requestVideoFrameCallback`, `ImageCapture` + canvas fallback,
//! `MediaRecorder` codec probing, blob-URL tracking, and `visibilitychange` / `pagehide` cleanup).

pub(crate) mod capture;
pub(crate) mod controls;

use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = "
const pendingOps = new Map(), sessions = new Map(), previews = new Map(), watchers = new Map(), blobUrls = new Map();
let cachedCamPerm = 0, cachedMicPerm = 0, camPermStatus = null, micPermStatus = null;
const mapPerm = (s) => (s === 'granted' ? 1 : s === 'denied' ? 2 : 0);
const cleanStr = (s) => String(s || '').replace(/[\\t\\r\\n]/g, ' ');
const scheduleAsync = (fn) => {
  const run = () => { try { fn(); } catch (_) {} };
  if (typeof queueMicrotask === 'function') queueMicrotask(run); else Promise.resolve().then(run);
};

function probePerm(name, isMic) {
  try {
    if ((isMic ? micPermStatus : camPermStatus) || typeof navigator === 'undefined' || !navigator.permissions?.query) return;
    Promise.resolve(navigator.permissions.query({ name })).then((st) => {
      if (!st) return;
      const sync = () => { const v = mapPerm(st.state); if (isMic) cachedMicPerm = v; else cachedCamPerm = v; };
      sync(); if (isMic) micPermStatus = st; else camPermStatus = st;
      try { st.onchange = sync; } catch (_) {}
    }, () => {});
  } catch (_) {}
}

function trackBlobUrl(instId, blob) {
  const url = URL.createObjectURL(blob);
  let set = blobUrls.get(instId);
  if (!set) { set = new Set(); blobUrls.set(instId, set); }
  while (set.size >= 64) {
    const oldest = set.values().next().value;
    set.delete(oldest); try { URL.revokeObjectURL(oldest); } catch (_) {}
  }
  set.add(url); return url;
}

function inferFacing(label) {
  const low = String(label || '').toLowerCase();
  if (/front|facetime|selfie|user/.test(low)) return 1;
  if (/back|rear|environment/.test(low)) return 0;
  if (/usb|external|virtual|fake|obs/.test(low)) return 2;
  return 3;
}

function enumerateVideoInputs(onList) {
  try {
    if (typeof navigator === 'undefined' || !navigator.mediaDevices?.enumerateDevices) return;
    Promise.resolve(navigator.mediaDevices.enumerateDevices()).then((list) => {
      const rows = [];
      let i = 0;
      for (const d of list || []) {
        if (d?.kind === 'videoinput') {
          i += 1;
          const id = cleanStr(d.deviceId || `web-cam-${i}`);
          const label = cleanStr(d.label || `Camera ${i}`);
          rows.push(`${id}\\t${label}\\t${inferFacing(label)}`);
        }
      }
      try { onList(rows.join('\\n')); } catch (_) {}
    }, () => {});
  } catch (_) {}
}

function refreshDevicesForInstance(instId) {
  const w = watchers.get(instId);
  if (w?.onDevices) enumerateVideoInputs(w.onDevices);
}

function buildVideoConstraints(deviceId, pos, w, h, fps) {
  const v = {};
  if (deviceId) v.deviceId = { ideal: deviceId };
  else if (pos === 1) v.facingMode = { ideal: 'user' };
  else if (pos === 0) v.facingMode = { ideal: 'environment' };
  if (w > 0) v.width = { ideal: w };
  if (h > 0) v.height = { ideal: h };
  if (fps > 0) v.frameRate = { ideal: fps };
  return v;
}

function buildConstraints(deviceId, pos, w, h, fps, audio) {
  const v = buildVideoConstraints(deviceId, pos, w, h, fps);
  return { video: Object.keys(v).length ? v : true, audio: Boolean(audio) };
}

function formatSessionMeta(vt, deviceId, pos) {
  const st = vt?.getSettings?.() || {}, caps = vt?.getCapabilities?.() || {};
  const rw = Number(st.width) || 640, rh = Number(st.height) || 480, rfps = Number(st.frameRate) || 30;
  const facing = String(st.facingMode || ''), isFront = facing === 'user' || (facing === '' && pos === 1);
  const minZ = Number.isFinite(caps?.zoom?.min) ? caps.zoom.min : 1, maxZ = Number.isFinite(caps?.zoom?.max) ? caps.zoom.max : 1;
  const minE = Number.isFinite(caps?.exposureCompensation?.min) ? caps.exposureCompensation.min : 0, maxE = Number.isFinite(caps?.exposureCompensation?.max) ? caps.exposureCompensation.max : 0;
  const resolvedId = cleanStr(st.deviceId || deviceId || '');
  return { rw, rh, rfps, isFront, resolvedId, meta: `${rw}\\t${rh}\\t${rfps}\\t${isFront ? 1 : 0}\\t${caps?.torch ? 1 : 0}\\t${minZ}\\t${maxZ}\\t${minE}\\t${maxE}\\t${resolvedId}` };
}

function clampPhotoDim(val, range) {
  if (!range || !Number.isFinite(range.min) || !Number.isFinite(range.max) || range.max < range.min) return undefined;
  let v = Math.max(range.min, Math.min(range.max, val));
  if (Number.isFinite(range.step) && range.step > 0) {
    v = range.min + Math.floor((v - range.min) / range.step) * range.step;
    v = Math.max(range.min, Math.min(range.max, v));
  }
  return v;
}

function startRvfcLoop(entry, el) {
  if (!el || entry.frameLoopCancel || typeof el.requestVideoFrameCallback !== 'function') return;
  let stopped = false, handle = 0;
  entry.frameLoopEl = el;
  const tick = (_now, meta) => {
    if (stopped || sessions.get(entry.sessionId) !== entry) return;
    entry.frameSeq += 1;
    entry.lastFrameW = meta?.width || el.videoWidth || entry.width;
    entry.lastFrameH = meta?.height || el.videoHeight || entry.height;
    const tsUs = Math.round(((meta?.mediaTime ?? performance.now() / 1000)) * 1e6);
    try { entry.onFrame?.(entry.sessionId, entry.lastFrameW, entry.lastFrameH, tsUs); } catch (_) {}
    if (!stopped && sessions.get(entry.sessionId) === entry) {
      try { handle = el.requestVideoFrameCallback(tick); } catch (_) {}
    }
  };
  entry.frameLoopCancel = () => {
    stopped = true;
    if (entry.frameLoopEl === el) entry.frameLoopEl = null;
    try { if (handle && el.cancelVideoFrameCallback) el.cancelVideoFrameCallback(handle); } catch (_) {}
  };
  try { handle = el.requestVideoFrameCallback(tick); } catch (_) {}
}

function releaseRvfcIfBound(sessionId, el) {
  const entry = sessionId ? sessions.get(sessionId) : null;
  if (!entry || !entry.frameLoopEl || entry.frameLoopEl !== el) return;
  try { entry.frameLoopCancel?.(); } catch (_) {}
  entry.frameLoopCancel = null;
  entry.frameLoopEl = null;
  if (entry.enableFrameProc) {
    for (const other of previews.values()) {
      if (other.sessionId === entry.sessionId && other.el) { startRvfcLoop(entry, other.el); break; }
    }
  }
}

function startFrameLoop(entry) {
  if (!entry.enableFrameProc || !entry.videoTrack || entry.frameLoopCancel) return;
  if (typeof MediaStreamTrackProcessor === 'function') {
    try {
      const reader = new MediaStreamTrackProcessor({ track: entry.videoTrack }).readable.getReader();
      let stopped = false;
      entry.frameLoopCancel = () => { stopped = true; try { reader.cancel().catch(() => {}); } catch (_) {} };
      (async () => {
        try {
          while (!stopped) {
            const res = await reader.read();
            if (!res || res.done || !res.value) break;
            const frame = res.value;
            if (stopped || sessions.get(entry.sessionId) !== entry) { try { frame.close(); } catch (_) {} break; }
            try {
              entry.frameSeq += 1;
              entry.lastFrameW = frame.displayWidth || frame.codedWidth || entry.width;
              entry.lastFrameH = frame.displayHeight || frame.codedHeight || entry.height;
              try { entry.onFrame?.(entry.sessionId, entry.lastFrameW, entry.lastFrameH, Number(frame.timestamp || 0)); } catch (_) {}
            } finally { try { frame.close(); } catch (_) {} }
          }
        } catch (_) {} finally { try { reader.releaseLock(); } catch (_) {} }
      })();
      return;
    } catch (_) {}
  }
  for (const p of previews.values()) if (p.sessionId === entry.sessionId && p.el) { startRvfcLoop(entry, p.el); return; }
}

function applyPreviewEntry(p) {
  const el = p.el;
  if (!el) return;
  try {
    el.autoplay = true; el.playsInline = true; el.muted = true;
    el.setAttribute('autoplay', ''); el.setAttribute('playsinline', ''); el.setAttribute('muted', '');
    el.style.objectFit = p.fit || 'cover';
  } catch (_) {}
  const entry = p.sessionId ? sessions.get(p.sessionId) : null;
  const mirror = p.mirror === 2 || (p.mirror === 0 && Boolean(entry?.isFront));
  try { el.style.scale = mirror ? '-1 1' : ''; } catch (_) {}
  if (entry?.stream) {
    try {
      if (el.srcObject !== entry.stream) el.srcObject = entry.stream;
      if (entry.active) { const pr = el.play(); if (pr?.catch) pr.catch(() => {}); }
      else el.pause();
      if (entry.enableFrameProc && !entry.frameLoopCancel) startRvfcLoop(entry, el);
    } catch (_) {}
  } else if (el.srcObject) {
    try { el.pause(); } catch (_) {}
    try { el.srcObject = null; } catch (_) {}
  }
}

function reattachPreviews(sessionId) {
  for (const p of previews.values()) if (p.sessionId === sessionId) applyPreviewEntry(p);
}

function stopTracks(stream) {
  for (const t of stream?.getTracks?.() || []) try { t.stop(); } catch (_) {}
}

function teardownEntry(entry) {
  try { entry.zoomRampCancel?.(); } catch (_) {}
  entry.zoomRampCancel = null;
  try { entry.frameLoopCancel?.(); } catch (_) {}
  entry.frameLoopCancel = null;
  entry.frameLoopEl = null;
  entry.stopping = false;
  if (entry.recorder) {
    try {
      entry.recorder.ondataavailable = null; entry.recorder.onstop = null; entry.recorder.onerror = null;
      if (entry.recorder.state !== 'inactive') entry.recorder.stop();
    } catch (_) {}
    entry.recorder = null; entry.chunks = [];
  }
  if (entry.videoTrack) {
    try {
      if (entry.onEnded) entry.videoTrack.removeEventListener('ended', entry.onEnded);
      if (entry.onMute) entry.videoTrack.removeEventListener('mute', entry.onMute);
      if (entry.onUnmute) entry.videoTrack.removeEventListener('unmute', entry.onUnmute);
    } catch (_) {}
  }
  stopTracks(entry.stream);
  entry.stream = null; entry.videoTrack = null; entry.audioTrack = null;
}

function findReadyVideo(sessionId) {
  for (const p of previews.values()) {
    if (p.sessionId === sessionId && p.el && p.el.readyState >= 2 && p.el.videoWidth > 0) return p.el;
  }
  return null;
}

async function captureCanvasBlob(entry, quality, failFast) {
  let video = findReadyVideo(entry.sessionId), tmp = null;
  try {
    if (failFast && (!entry.active || !video)) throw new DOMException('', 'NotFoundError');
    if (!video) {
      tmp = document.createElement('video');
      tmp.muted = true; tmp.playsInline = true; tmp.autoplay = true; tmp.srcObject = entry.stream;
      try { await tmp.play(); } catch (_) {}
      await new Promise((res, rej) => {
        if (tmp.readyState >= 2 && tmp.videoWidth > 0) return res();
        let done = false;
        const fin = (ok) => { if (!done) { done = true; clearTimeout(t); ok ? res() : rej(new DOMException('', 'NotReadableError')); } };
        const t = setTimeout(() => fin(tmp.readyState >= 2 && tmp.videoWidth > 0), 1500);
        tmp.addEventListener('loadeddata', () => fin(true), { once: true });
        tmp.addEventListener('canplay', () => fin(true), { once: true });
      });
      video = tmp;
    }
    let w = video.videoWidth || entry.width || 640, h = video.videoHeight || entry.height || 480;
    if (!failFast && entry.maxPhotoW > 0 && entry.maxPhotoH > 0 && (w > entry.maxPhotoW || h > entry.maxPhotoH)) {
      const s = Math.min(entry.maxPhotoW / w, entry.maxPhotoH / h);
      w = Math.max(1, Math.round(w * s)); h = Math.max(1, Math.round(h * s));
    }
    const c = document.createElement('canvas'); c.width = w; c.height = h;
    const ctx = c.getContext('2d');
    if (!ctx) throw new DOMException('', 'NotSupportedError');
    ctx.drawImage(video, 0, 0, w, h);
    const q = Math.max(0.01, Math.min(1.0, (quality || (failFast ? 85 : 90)) / 100));
    const blob = await new Promise((res) => (failFast
      ? c.toBlob(res, 'image/jpeg', q)
      : c.toBlob((b) => (b?.size ? res(b) : c.toBlob(res, 'image/png')), 'image/jpeg', q)));
    if (!blob?.size) throw new DOMException('', 'IoError');
    return { blob, width: w, height: h };
  } finally {
    if (tmp) { try { tmp.pause(); } catch (_) {} tmp.srcObject = null; }
  }
}

export function nve_web_cam_capabilities(instId) {
  const hasGum = typeof navigator !== 'undefined' && typeof navigator.mediaDevices?.getUserMedia === 'function';
  let bits = (hasGum ? 1 : 0) | (hasGum && (typeof ImageCapture === 'function' || typeof document !== 'undefined') ? 2 : 0) | (hasGum && typeof MediaRecorder === 'function' ? 4 : 0);
  for (const s of sessions.values()) {
    try { if (s.instanceId === instId && s.videoTrack?.getCapabilities?.()?.torch) { bits |= 8; break; } } catch (_) {}
  }
  return bits;
}

export function nve_web_cam_check_permission(includeAudio) {
  if (!camPermStatus) probePerm('camera', false);
  if (includeAudio && !micPermStatus) probePerm('microphone', true);
  if (!includeAudio) return cachedCamPerm;
  if (cachedCamPerm === 2 || cachedMicPerm === 2) return 2;
  if (cachedCamPerm === 1 && cachedMicPerm === 1) return 1;
  return 0;
}

export function nve_web_cam_request_permission(token, instId, includeAudio, onOk, onErr) {
  try {
    if (typeof navigator === 'undefined' || !navigator.mediaDevices?.getUserMedia) return false;
    pendingOps.set(token, { cancelled: false, instId, sessionId: 0, onOk, onErr });
    Promise.resolve(navigator.mediaDevices.getUserMedia({ video: true, audio: Boolean(includeAudio) })).then(
      (stream) => {
        stopTracks(stream); cachedCamPerm = 1; if (includeAudio) cachedMicPerm = 1;
        refreshDevicesForInstance(instId);
        const cur = pendingOps.get(token);
        if (cur && !cur.cancelled) { pendingOps.delete(token); cur.onOk('1'); }
      },
      (err) => {
        const name = err?.name ? String(err.name) : '', cur = pendingOps.get(token);
        if (cur && !cur.cancelled) {
          pendingOps.delete(token);
          if (name === 'NotAllowedError' || name === 'SecurityError' || name === 'PermissionDeniedError') {
            cachedCamPerm = 2; cur.onOk('2');
          } else cur.onErr(name);
        }
      }
    );
    return true;
  } catch (_) { pendingOps.delete(token); return false; }
}

export function nve_web_cam_attach_watcher(instId, onDeviceChange, onDevices, onInterrupted, onPageHideCb) {
  nve_web_cam_detach_watcher(instId);
  const md = typeof navigator !== 'undefined' ? navigator.mediaDevices || null : null;
  const onDev = () => { enumerateVideoInputs(onDevices); try { onDeviceChange(); } catch (_) {} };
  const onVis = () => {
    if (typeof document === 'undefined' || !document.hidden) return;
    for (const [sid, s] of Array.from(sessions.entries())) {
      if (s.instanceId === instId && s.active) {
        if (s.recorder && s.recorder.state === 'recording') {
          try { s.recorder.pause(); s.recordingPauseStart = performance.now(); } catch (_) {}
        }
        s.active = false;
        for (const t of s.stream?.getTracks?.() || []) try { t.enabled = false; } catch (_) {}
        reattachPreviews(sid);
        try { onInterrupted(sid, 0); } catch (_) {}
      }
    }
  };
  const onPageHide = () => {
    for (const [sid, s] of Array.from(sessions.entries())) {
      if (s.instanceId === instId) {
        try { onPageHideCb(sid); } catch (_) { nve_web_cam_close_session(instId, sid); }
      }
    }
  };
  try { md?.addEventListener?.('devicechange', onDev); } catch (_) {}
  if (typeof document !== 'undefined') document.addEventListener?.('visibilitychange', onVis);
  if (typeof window !== 'undefined') window.addEventListener?.('pagehide', onPageHide);
  watchers.set(instId, { md, onDevices, onDev, onVis, onPageHide });
  enumerateVideoInputs(onDevices);
}

export function nve_web_cam_detach_watcher(instId) {
  const w = watchers.get(instId);
  if (!w) return;
  watchers.delete(instId);
  try { w.md?.removeEventListener?.('devicechange', w.onDev); } catch (_) {}
  if (typeof document !== 'undefined') try { document.removeEventListener?.('visibilitychange', w.onVis); } catch (_) {}
  if (typeof window !== 'undefined') try { window.removeEventListener?.('pagehide', w.onPageHide); } catch (_) {}
}

export function nve_web_cam_open_session(token, instId, sessionId, isConfigure, deviceId, pos, w, h, fps, maxPhotoW, maxPhotoH, audio, frameProc, active, onOk, onErr, onTrack, onFrame) {
  try {
    if (typeof navigator === 'undefined' || !navigator.mediaDevices?.getUserMedia) return false;
    pendingOps.set(token, { cancelled: false, instId, sessionId, onOk, onErr });
    (async () => {
      try {
        const prev = sessions.get(sessionId);
        let toreDownPrev = false;
        if ((isConfigure && (!prev || prev.instanceId !== instId)) || (prev && prev.instanceId !== instId)) {
          const cur = pendingOps.get(token);
          if (cur && !cur.cancelled) { pendingOps.delete(token); cur.onErr('NotFoundError'); }
          return;
        }
        const sameFacing = (pos === 0 && !prev?.isFront) || (pos === 1 && Boolean(prev?.isFront)) || (pos !== 0 && pos !== 1);
        const sameDevice = Boolean(isConfigure && prev && (deviceId ? deviceId === prev.deviceId : sameFacing));
        const sameAudio = Boolean(isConfigure && prev && Boolean(audio) === Boolean(prev.audioEnabled));
        if (sameDevice && sameAudio && prev.videoTrack?.readyState === 'live' && typeof prev.videoTrack.applyConstraints === 'function') {
          try {
            const vc = buildVideoConstraints('', pos, w, h, fps);
            if (Object.keys(vc).length) await prev.videoTrack.applyConstraints(vc);
            const cur = pendingOps.get(token);
            if (!cur || cur.cancelled || sessions.get(sessionId) !== prev) { pendingOps.delete(token); return; }
            pendingOps.delete(token);
            const info = formatSessionMeta(prev.videoTrack, prev.deviceId, pos);
            prev.width = info.rw; prev.height = info.rh; prev.fps = info.rfps; prev.isFront = info.isFront;
            prev.maxPhotoW = maxPhotoW; prev.maxPhotoH = maxPhotoH;
            prev.active = Boolean(active); prev.enableFrameProc = Boolean(frameProc);
            prev.onTrackCb = onTrack; prev.onFrame = onFrame;
            for (const t of prev.stream?.getTracks?.() || []) try { t.enabled = prev.active; } catch (_) {}
            if (!prev.enableFrameProc && prev.frameLoopCancel) { try { prev.frameLoopCancel(); } catch (_) {} prev.frameLoopCancel = null; }
            reattachPreviews(sessionId);
            if (prev.enableFrameProc) startFrameLoop(prev);
            cur.onOk(info.meta);
            return;
          } catch (_) { /* Fall back to full reopen after stopping old tracks below. */ }
        }
        // Stop existing tracks BEFORE getUserMedia so exclusive-access cameras don't fail with NotReadableError.
        if (prev) { teardownEntry(prev); toreDownPrev = true; }
        const stream = await navigator.mediaDevices.getUserMedia(buildConstraints(deviceId, pos, w, h, fps, audio));
        const cur = pendingOps.get(token);
        if (!cur || cur.cancelled) { stopTracks(stream); pendingOps.delete(token); return; }
        const livePrev = sessions.get(sessionId);
        if ((isConfigure && (!livePrev || livePrev.instanceId !== instId)) || (livePrev && livePrev.instanceId !== instId)) {
          stopTracks(stream); pendingOps.delete(token); cur.onErr('NotFoundError'); return;
        }
        pendingOps.delete(token);
        cachedCamPerm = 1; if (audio) cachedMicPerm = 1;
        if (livePrev && livePrev !== prev) teardownEntry(livePrev);
        const vt = stream.getVideoTracks?.()[0] || null, at = stream.getAudioTracks?.()[0] || null;
        const info = formatSessionMeta(vt, deviceId, pos);
        if (!active) for (const t of stream.getTracks()) try { t.enabled = false; } catch (_) {}
        const entry = {
          instanceId: instId, sessionId, stream, videoTrack: vt, audioTrack: at,
          deviceId: info.resolvedId, audioEnabled: Boolean(audio),
          width: info.rw, height: info.rh, fps: info.rfps, isFront: info.isFront,
          maxPhotoW, maxPhotoH, active: Boolean(active), enableFrameProc: Boolean(frameProc),
          frameLoopCancel: null, frameLoopEl: null, frameSeq: 0, lastFrameW: info.rw, lastFrameH: info.rh,
          onTrackCb: onTrack, onFrame,
          recorder: null, recorderMime: '', stopping: false, chunks: [], bytesWritten: 0,
          recordingStartMs: 0, recordingPausedMs: 0, recordingPauseStart: 0, recordingHasAudio: false,
          onEnded: null, onMute: null, onUnmute: null, frameCanvas: null, zoomRampCancel: null,
        };
        if (vt?.addEventListener) {
          entry.onEnded = () => { if (sessions.get(sessionId) === entry) try { entry.onTrackCb?.(sessionId, 1); } catch (_) {} };
          entry.onMute = () => { if (sessions.get(sessionId) === entry) try { entry.onTrackCb?.(sessionId, 2); } catch (_) {} };
          entry.onUnmute = () => { if (sessions.get(sessionId) === entry) try { entry.onTrackCb?.(sessionId, 3); } catch (_) {} };
          vt.addEventListener('ended', entry.onEnded);
          vt.addEventListener('mute', entry.onMute);
          vt.addEventListener('unmute', entry.onUnmute);
        }
        sessions.set(sessionId, entry);
        reattachPreviews(sessionId);
        startFrameLoop(entry);
        refreshDevicesForInstance(instId);
        cur.onOk(info.meta);
      } catch (err) {
        if (toreDownPrev && prev && sessions.get(sessionId) === prev) {
          sessions.delete(sessionId);
          reattachPreviews(sessionId);
          try { prev.onTrackCb?.(sessionId, 1); } catch (_) {}
        }
        const cur = pendingOps.get(token);
        if (cur && !cur.cancelled) {
          pendingOps.delete(token);
          const name = err?.name ? String(err.name) : '';
          if (name === 'NotAllowedError' || name === 'SecurityError' || name === 'PermissionDeniedError') cachedCamPerm = 2;
          cur.onErr(name);
        }
      }
    })();
    return true;
  } catch (_) { pendingOps.delete(token); return false; }
}

export function nve_web_cam_set_active(instId, sessionId, active) {
  const entry = sessions.get(sessionId);
  if (!entry || entry.instanceId !== instId) return false;
  entry.active = Boolean(active);
  for (const t of entry.stream?.getTracks?.() || []) try { t.enabled = entry.active; } catch (_) {}
  reattachPreviews(sessionId);
  return true;
}

export function nve_web_cam_close_session(instId, sessionId) {
  const entry = sessions.get(sessionId);
  if (!entry || entry.instanceId !== instId) return false;
  for (const [tok, op] of Array.from(pendingOps.entries())) {
    if (op.instId === instId && op.sessionId === sessionId) { op.cancelled = true; pendingOps.delete(tok); }
  }
  sessions.delete(sessionId);
  teardownEntry(entry);
  reattachPreviews(sessionId);
  return true;
}

export function nve_web_cam_session_entry(instId, sessionId) { const e = sessions.get(sessionId); return e && e.instanceId === instId ? e : null; }
export function nve_web_cam_ready_video(sessionId) { return findReadyVideo(sessionId); }

function runPhotoOrSnapshot(token, instId, sessionId, useImageCapture, quality, onOk, onErr) {
  const entry = sessions.get(sessionId);
  if (!entry || entry.instanceId !== instId || !entry.videoTrack) return false;
  if (!useImageCapture && (!entry.active || !findReadyVideo(sessionId))) return false;
  pendingOps.set(token, { cancelled: false, instId, sessionId, onOk, onErr });
  (async () => {
    try {
      let blob = null, width = entry.width || 640, height = entry.height || 480;
      if (useImageCapture && typeof ImageCapture === 'function' && entry.videoTrack.readyState === 'live') {
        try {
          const ic = new ImageCapture(entry.videoTrack);
          let settings = null;
          if (entry.maxPhotoW > 0 && entry.maxPhotoH > 0 && typeof ic.getPhotoCapabilities === 'function') {
            try {
              const caps = await ic.getPhotoCapabilities();
              const cw = clampPhotoDim(entry.maxPhotoW, caps?.imageWidth);
              const ch = clampPhotoDim(entry.maxPhotoH, caps?.imageHeight);
              if (cw !== undefined || ch !== undefined) {
                settings = {};
                if (cw !== undefined) settings.imageWidth = cw;
                if (ch !== undefined) settings.imageHeight = ch;
              }
            } catch (_) {}
          }
          let b = null;
          if (settings) { try { b = await ic.takePhoto(settings); } catch (_) { b = await ic.takePhoto(); } }
          else { b = await ic.takePhoto(); }
          if (b?.size > 0) {
            blob = b;
            if (typeof createImageBitmap === 'function') {
              try {
                const bmp = await createImageBitmap(b);
                try {
                  if (bmp.width > 0 && bmp.height > 0) {
                    width = bmp.width; height = bmp.height;
                    if (entry.maxPhotoW > 0 && entry.maxPhotoH > 0 && (width > entry.maxPhotoW || height > entry.maxPhotoH) && typeof document !== 'undefined') {
                      const s = Math.min(entry.maxPhotoW / width, entry.maxPhotoH / height);
                      const dw = Math.max(1, Math.round(width * s)), dh = Math.max(1, Math.round(height * s));
                      const c = document.createElement('canvas'); c.width = dw; c.height = dh;
                      const ctx = c.getContext('2d');
                      if (ctx) {
                        ctx.drawImage(bmp, 0, 0, dw, dh);
                        const q = Math.max(0.01, Math.min(1.0, (quality || 90) / 100));
                        const scaled = await new Promise((res) => c.toBlob((sb) => (sb?.size ? res(sb) : c.toBlob(res, 'image/png')), 'image/jpeg', q));
                        if (scaled?.size > 0) { blob = scaled; width = dw; height = dh; }
                      }
                    }
                  }
                } finally { bmp.close(); }
              } catch (_) {}
            }
          }
        } catch (_) { blob = null; }
      }
      if (!blob) {
        const curMid = pendingOps.get(token);
        if (!curMid || curMid.cancelled || sessions.get(sessionId) !== entry) { pendingOps.delete(token); return; }
        const cap = await captureCanvasBlob(entry, quality, !useImageCapture);
        blob = cap.blob; width = cap.width; height = cap.height;
      }
      const cur = pendingOps.get(token);
      if (!cur || cur.cancelled || sessions.get(sessionId) !== entry) { pendingOps.delete(token); return; }
      pendingOps.delete(token);
      const url = trackBlobUrl(instId, blob);
      const tsMs = Math.max(1, Math.round(performance.timeOrigin ? performance.timeOrigin + performance.now() : Date.now()));
      cur.onOk(`${url}\\t${width}\\t${height}\\t${entry.isFront ? 1 : 0}\\t${tsMs}`);
    } catch (err) {
      const cur = pendingOps.get(token);
      if (cur && !cur.cancelled) { pendingOps.delete(token); cur.onErr(err?.name ? String(err.name) : 'IoError'); }
    }
  })();
  return true;
}
export function nve_web_cam_take_photo(token, instId, sessionId, quality, onOk, onErr) { return runPhotoOrSnapshot(token, instId, sessionId, true, quality, onOk, onErr); }
export function nve_web_cam_take_snapshot(token, instId, sessionId, quality, onOk, onErr) { return runPhotoOrSnapshot(token, instId, sessionId, false, quality, onOk, onErr); }

export function nve_web_cam_stop_recording(token, instId, sessionId, onOk, onErr) {
  const e = sessions.get(sessionId);
  if (!e || e.instanceId !== instId) return -5;
  if (!e.recorder || e.stopping) return -4;
  e.stopping = true;
  pendingOps.set(token, { cancelled: false, instId, sessionId, onOk, onErr });
  const rec = e.recorder;
  const resetRec = () => { e.recorder = null; e.chunks = []; e.recordingPauseStart = 0; e.stopping = false; };
  const finalize = () => {
    const cur = pendingOps.get(token); pendingOps.delete(token);
    const blob = new Blob(e.chunks, { type: e.recorderMime || 'video/webm' });
    const paused = e.recordingPausedMs + (e.recordingPauseStart ? performance.now() - e.recordingPauseStart : 0);
    const dur = Math.max(1, Math.round(performance.now() - e.recordingStartMs - paused));
    const v = findReadyVideo(sessionId), w = v?.videoWidth || e.width || 640, h = v?.videoHeight || e.height || 480;
    const hasAudio = e.recordingHasAudio;
    resetRec();
    if (!cur || cur.cancelled) return;
    if (!blob.size) { cur.onErr('IoError'); return; }
    cur.onOk(`${trackBlobUrl(instId, blob)}\\t${dur}\\t${blob.size}\\t${w}\\t${h}\\t${hasAudio ? 1 : 0}`);
  };
  rec.onstop = finalize;
  rec.onerror = (ev) => {
    const cur = pendingOps.get(token); pendingOps.delete(token); resetRec();
    if (cur && !cur.cancelled) cur.onErr(ev?.error?.name ? String(ev.error.name) : 'IoError');
  };
  try { if (rec.state === 'inactive') scheduleAsync(finalize); else rec.stop(); } catch (err) {
    const name = err?.name ? String(err.name) : 'IoError';
    scheduleAsync(() => { const cur = pendingOps.get(token); pendingOps.delete(token); resetRec(); if (cur && !cur.cancelled) cur.onErr(name); });
  }
  return 0;
}

export function nve_web_cam_sync_preview(key, el, sessionId, fit, mirror) {
  const prev = previews.get(key);
  if (prev && (prev.sessionId !== sessionId || prev.el !== el)) releaseRvfcIfBound(prev.sessionId, prev.el);
  const entry = { el, sessionId, fit, mirror }; previews.set(key, entry); applyPreviewEntry(entry);
}

export function nve_web_cam_detach_preview(key) {
  const p = previews.get(key);
  if (!p) return;
  previews.delete(key);
  if (p.el?.srcObject) { try { p.el.pause(); } catch (_) {} try { p.el.srcObject = null; } catch (_) {} }
  releaseRvfcIfBound(p.sessionId, p.el);
}

export function nve_web_cam_detach_previews_for_prefix(prefix) { for (const key of Array.from(previews.keys())) if (key.startsWith(prefix)) nve_web_cam_detach_preview(key); }
export function nve_web_cam_is_session_front(sessionId) { return Boolean(sessions.get(sessionId)?.isFront); }

export function nve_web_cam_revoke_url(url) {
  if (!url || typeof url !== 'string') return;
  for (const [id, set] of blobUrls.entries()) if (set.delete(url)) { if (!set.size) blobUrls.delete(id); break; }
  try { if (url.startsWith('blob:')) URL.revokeObjectURL(url); } catch (_) {}
}

export function nve_web_cam_revoke_urls_for_instance(instId) {
  const set = blobUrls.get(instId); if (!set) return;
  blobUrls.delete(instId); for (const u of set) try { URL.revokeObjectURL(u); } catch (_) {}
}

export function nve_web_cam_cancel(token) { const op = pendingOps.get(token); if (op) op.cancelled = true; pendingOps.delete(token); }
export function nve_web_cam_counts() {
  let blobs = 0; for (const set of blobUrls.values()) blobs += set.size;
  return new Uint32Array([pendingOps.size, sessions.size, previews.size, watchers.size, blobs]);
}
export function nve_web_cam_schedule_reap(cb) { scheduleAsync(cb); }
")]
extern "C" {
    pub(crate) fn nve_web_cam_capabilities(inst_id: f64) -> u32;
    pub(crate) fn nve_web_cam_check_permission(include_audio: bool) -> u8;
    pub(crate) fn nve_web_cam_request_permission(token: f64, inst_id: f64, include_audio: bool, on_ok: &JsValue, on_err: &JsValue) -> bool;
    pub(crate) fn nve_web_cam_attach_watcher(inst_id: f64, on_device_change: &JsValue, on_devices: &JsValue, on_interrupted: &JsValue, on_page_hide: &JsValue);
    pub(crate) fn nve_web_cam_detach_watcher(inst_id: f64);
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn nve_web_cam_open_session(token: f64, inst_id: f64, session_id: u32, is_configure: bool, device_id: &str, pos: u8, w: u32, h: u32, fps: f32, max_photo_w: u32, max_photo_h: u32, audio: bool, frame_proc: bool, active: bool, on_ok: &JsValue, on_err: &JsValue, on_track: &JsValue, on_frame: &JsValue) -> bool;
    pub(crate) fn nve_web_cam_set_active(inst_id: f64, session_id: u32, active: bool) -> bool;
    pub(crate) fn nve_web_cam_close_session(inst_id: f64, session_id: u32) -> bool;
    pub(crate) fn nve_web_cam_session_entry(inst_id: f64, session_id: u32) -> JsValue;
    pub(crate) fn nve_web_cam_ready_video(session_id: u32) -> JsValue;
    pub(crate) fn nve_web_cam_take_photo(token: f64, inst_id: f64, session_id: u32, quality: u8, on_ok: &JsValue, on_err: &JsValue) -> bool;
    pub(crate) fn nve_web_cam_take_snapshot(token: f64, inst_id: f64, session_id: u32, quality: u8, on_ok: &JsValue, on_err: &JsValue) -> bool;
    pub(crate) fn nve_web_cam_stop_recording(token: f64, inst_id: f64, session_id: u32, on_ok: &JsValue, on_err: &JsValue) -> i32;
    pub(crate) fn nve_web_cam_sync_preview(key: &str, el: &JsValue, session_id: u32, fit: &str, mirror: u8);
    pub(crate) fn nve_web_cam_detach_preview(key: &str);
    pub(crate) fn nve_web_cam_detach_previews_for_prefix(prefix: &str);
    pub(crate) fn nve_web_cam_is_session_front(session_id: u32) -> bool;
    pub(crate) fn nve_web_cam_revoke_url(url: &str);
    pub(crate) fn nve_web_cam_revoke_urls_for_instance(inst_id: f64);
    pub(crate) fn nve_web_cam_cancel(token: f64);
    pub(crate) fn nve_web_cam_counts() -> js_sys::Uint32Array;
    pub(crate) fn nve_web_cam_schedule_reap(cb: &JsValue);
}
