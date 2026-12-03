//! Browser `MediaRecorder` lifecycle (start/pause/resume) and RGBA frame readback helpers for
//! `nve-camera-web`, operating on the session entry object returned by `wasm_js`.

use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = "
function pickMime(hasAudio) {
  if (typeof MediaRecorder === 'undefined' || !MediaRecorder.isTypeSupported) return '';
  const list = hasAudio
    ? ['video/webm;codecs=vp9,opus', 'video/webm;codecs=vp8,opus', 'video/mp4;codecs=avc1.42E01E,mp4a.40.2', 'video/webm', 'video/mp4']
    : ['video/webm;codecs=vp9', 'video/webm;codecs=vp8', 'video/mp4;codecs=avc1.42E01E', 'video/mp4;codecs=h264', 'video/webm', 'video/mp4'];
  for (const m of list) try { if (MediaRecorder.isTypeSupported(m)) return m; } catch (_) {}
  return '';
}

export function nve_web_cam_start_recording_entry(entry, sessionId, enableAudio, bitrateBps, onProgress, onRecErr) {
  if (!entry || !entry.videoTrack) return -5;
  if (typeof MediaRecorder !== 'function') return -2;
  if (entry.recorder || entry.stopping) return -4;
  try {
    const hasAudio = Boolean(enableAudio && entry.audioTrack);
    const stream = hasAudio ? entry.stream : new MediaStream([entry.videoTrack]);
    const mime = pickMime(hasAudio);
    const opts = {};
    if (mime) opts.mimeType = mime;
    if (bitrateBps > 0) opts.videoBitsPerSecond = bitrateBps;
    const rec = new MediaRecorder(stream, opts);
    entry.recorder = rec; entry.recorderMime = mime || rec.mimeType || 'video/webm'; entry.stopping = false;
    entry.chunks = []; entry.bytesWritten = 0; entry.recordingStartMs = performance.now();
    entry.recordingPausedMs = 0; entry.recordingPauseStart = 0; entry.recordingHasAudio = hasAudio;
    rec.ondataavailable = (ev) => {
      if (ev?.data?.size > 0 && entry.recorder === rec) {
        entry.chunks.push(ev.data); entry.bytesWritten += ev.data.size;
        const paused = entry.recordingPausedMs + (entry.recordingPauseStart ? performance.now() - entry.recordingPauseStart : 0);
        try { onProgress(sessionId, Math.max(1, Math.round(performance.now() - entry.recordingStartMs - paused)), entry.bytesWritten); } catch (_) {}
      }
    };
    rec.onerror = (ev) => {
      if (entry.recorder !== rec) return;
      entry.recorder = null; entry.chunks = []; entry.stopping = false; entry.recordingPauseStart = 0;
      try { onRecErr(ev?.error?.name ? String(ev.error.name) : 'IoError'); } catch (_) {}
    };
    rec.start(250);
    return 0;
  } catch (_) { entry.recorder = null; entry.stopping = false; return -2; }
}

export function nve_web_cam_pause_recording_entry(e) {
  if (!e) return -5;
  if (e.recorder?.state !== 'recording') return -4;
  try { e.recorder.pause(); e.recordingPauseStart = performance.now(); return 0; } catch (_) { return -2; }
}

export function nve_web_cam_resume_recording_entry(e) {
  if (!e) return -5;
  if (e.recorder?.state !== 'paused') return -4;
  try {
    e.recorder.resume();
    if (e.recordingPauseStart > 0) { e.recordingPausedMs += performance.now() - e.recordingPauseStart; e.recordingPauseStart = 0; }
    return 0;
  } catch (_) { return -2; }
}

export function nve_web_cam_read_frame_rgba_entry(e, v) {
  if (!e || !v) return new Uint8Array(0);
  const w = v.videoWidth || e.width || 0, h = v.videoHeight || e.height || 0;
  if (w <= 0 || h <= 0) return new Uint8Array(0);
  if (!e.frameCanvas) e.frameCanvas = document.createElement('canvas');
  e.frameCanvas.width = w; e.frameCanvas.height = h;
  const ctx = e.frameCanvas.getContext('2d', { willReadFrequently: true });
  if (!ctx) return new Uint8Array(0);
  ctx.drawImage(v, 0, 0, w, h);
  const img = ctx.getImageData(0, 0, w, h), out = new Uint8Array(8 + img.data.length);
  const dv = new DataView(out.buffer); dv.setUint32(0, w, true); dv.setUint32(4, h, true);
  out.set(img.data, 8); return out;
}
")]
extern "C" {
    pub(crate) fn nve_web_cam_start_recording_entry(
        entry: &JsValue,
        session_id: u32,
        enable_audio: bool,
        bitrate_bps: u32,
        on_progress: &JsValue,
        on_rec_err: &JsValue,
    ) -> i32;
    pub(crate) fn nve_web_cam_pause_recording_entry(entry: &JsValue) -> i32;
    pub(crate) fn nve_web_cam_resume_recording_entry(entry: &JsValue) -> i32;
    pub(crate) fn nve_web_cam_read_frame_rgba_entry(
        entry: &JsValue,
        video: &JsValue,
    ) -> js_sys::Uint8Array;
}
