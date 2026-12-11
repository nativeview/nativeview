// @ts-check
/**
 * Still capture and recording of the browser camera host: fast-path live `<video>` frame capture
 * when an active preview satisfies the shot (avoiding slow per-shot `ImageCapture` sensor
 * reconfiguration), bounded-timeout `ImageCapture.takePhoto` with instant preview fallback when
 * headless or requesting flash / higher-than-preview resolution, preview-frame snapshots, and
 * `MediaRecorder` recording with pause-aware duration accounting.
 */

/** @typedef {import('./session.js').Session} Session */
/** @typedef {import('./session.js').Status} Status */
/** @typedef {{ blob: Blob, width: number, height: number }} Still */

/** @typedef {{ imageWidth?: { min: number, max: number, step?: number }, imageHeight?: { min: number, max: number, step?: number }, fillLightMode?: ('auto' | 'off' | 'flash')[] }} PhotoCaps */
/** @typedef {{ imageWidth?: number, imageHeight?: number, fillLightMode?: 'auto' | 'off' | 'flash' }} PhotoSettings */
/** @typedef {{ takePhoto(settings?: PhotoSettings): Promise<Blob>, getPhotoCapabilities?(): Promise<PhotoCaps> }} ImageCaptureLike */

/** Maximum time to wait for `ImageCapture.takePhoto` before falling back to a live frame grab. */
export const IMAGE_CAPTURE_TIMEOUT_MS = 1200;

/**
 * @param {number} val
 * @param {{ min: number, max: number, step?: number } | undefined} range
 */
function clampToRange(val, range) {
  if (!range || !Number.isFinite(range.min) || !Number.isFinite(range.max) || range.max < range.min) return undefined;
  let v = Math.max(range.min, Math.min(range.max, val));
  const step = range.step ?? 0;
  if (Number.isFinite(step) && step > 0) v = Math.max(range.min, Math.min(range.max, range.min + Math.floor((v - range.min) / step) * step));
  return v;
}

/**
 * @param {HTMLCanvasElement} c
 * @param {number} quality `1..=100`
 * @param {boolean} pngFallback
 * @returns {Promise<Blob | null>}
 */
const encode = (c, quality, pngFallback) =>
  new Promise((res) => c.toBlob((b) => (b?.size || !pngFallback ? res(b) : c.toBlob(res, 'image/png')), 'image/jpeg', Math.max(0.01, Math.min(1, quality / 100))));

/**
 * Draws `source` scaled to fit `maxW` x `maxH` (unbounded when either is `0`) and encodes it.
 * @param {CanvasImageSource} source
 * @param {number} w
 * @param {number} h
 * @param {number} maxW
 * @param {number} maxH
 * @param {number} quality
 * @param {boolean} pngFallback
 * @returns {Promise<Still | null>}
 */
async function drawStill(source, w, h, maxW, maxH, quality, pngFallback) {
  if (maxW > 0 && maxH > 0 && (w > maxW || h > maxH)) {
    const k = Math.min(maxW / w, maxH / h);
    w = Math.max(1, Math.round(w * k));
    h = Math.max(1, Math.round(h * k));
  }
  const c = document.createElement('canvas');
  c.width = w;
  c.height = h;
  const ctx = c.getContext('2d');
  if (!ctx) return null;
  ctx.drawImage(source, 0, 0, w, h);
  const blob = await encode(c, quality, pngFallback);
  return blob?.size ? { blob, width: w, height: h } : null;
}

/**
 * Races `work` against `timeoutMs`, returning `null` on timeout and always clearing the timer.
 * @template T
 * @param {Promise<T | null>} work
 * @param {number} timeoutMs
 * @param {() => void} [onTimeout]
 * @returns {Promise<T | null>}
 */
function raceWithTimeout(work, timeoutMs, onTimeout) {
  if (!(timeoutMs > 0)) return work;
  /** @type {ReturnType<typeof setTimeout> | undefined} */
  let timer;
  const timeout = new Promise((resolve) => {
    timer = setTimeout(() => {
      onTimeout?.();
      resolve(null);
    }, timeoutMs);
  });
  // Suppress late rejections if the timeout wins first.
  const safe = work.catch(() => null);
  return Promise.race([safe, timeout]).finally(() => {
    if (timer !== undefined) clearTimeout(timer);
  });
}

/**
 * `ImageCapture.takePhoto` at the session's photo bound, bounded by `timeoutMs`; `null` when
 * unavailable, timed out, or failing.
 * @param {Session} s
 * @param {number} quality
 * @param {number} flash `CameraFlashMode` (`0` = Off, `1` = On, `2` = Auto)
 * @param {number} timeoutMs
 * @returns {Promise<Still | null>}
 */
async function imageCapturePhoto(s, quality, flash, timeoutMs) {
  const Ctor = /** @type {(new (t: MediaStreamTrack) => ImageCaptureLike) | undefined} */ (/** @type {any} */ (globalThis).ImageCapture);
  const vt = s.videoTrack;
  if (typeof Ctor !== 'function' || !vt || vt.readyState !== 'live') return null;
  let timedOut = false;
  const captureWork = (async () => {
    try {
      const ic = new Ctor(vt);
      /** @type {PhotoSettings | undefined} */
      let settings;
      const caps = ic.getPhotoCapabilities ? await ic.getPhotoCapabilities().catch(() => null) : null;
      if (timedOut) return null;
      if (s.maxPhotoW > 0 && s.maxPhotoH > 0) {
        const imageWidth = clampToRange(s.maxPhotoW, caps?.imageWidth);
        const imageHeight = clampToRange(s.maxPhotoH, caps?.imageHeight);
        if (imageWidth !== undefined || imageHeight !== undefined) {
          settings = { ...(imageWidth !== undefined && { imageWidth }), ...(imageHeight !== undefined && { imageHeight }) };
        }
      }
      /** @type {'off' | 'flash' | 'auto'} */
      const fillLightMode = flash === 1 ? 'flash' : flash === 2 ? 'auto' : 'off';
      const fillLightCaps = caps?.fillLightMode;
      if (Array.isArray(fillLightCaps) ? fillLightCaps.includes(fillLightMode) : flash !== 0) {
        settings = { ...settings, fillLightMode };
      }
      const blob = settings
        ? await ic.takePhoto(settings).catch(() => (timedOut ? null : ic.takePhoto()))
        : await ic.takePhoto();
      if (timedOut || !blob?.size) return null;
      if (typeof createImageBitmap !== 'function') return { blob, width: s.width || 640, height: s.height || 480 };
      const bmp = await createImageBitmap(blob);
      try {
        if (timedOut) return null;
        const fits = s.maxPhotoW <= 0 || s.maxPhotoH <= 0 || (bmp.width <= s.maxPhotoW && bmp.height <= s.maxPhotoH);
        if (fits) return { blob, width: bmp.width, height: bmp.height };
        const drawn = await drawStill(bmp, bmp.width, bmp.height, s.maxPhotoW, s.maxPhotoH, quality, true);
        if (timedOut) return null;
        return drawn ?? { blob, width: bmp.width, height: bmp.height };
      } finally {
        bmp.close();
      }
    } catch (_) {
      return null;
    }
  })();
  return raceWithTimeout(captureWork, timeoutMs, () => {
    timedOut = true;
  });
}

/**
 * A ready preview `<video>`, else a temporary one on the session stream (1.5 s to first frame).
 * @param {Session} s
 * @param {HTMLVideoElement | null} preview
 * @param {Status} status
 */
async function frameSource(s, preview, status) {
  if (preview && preview.readyState >= 2 && preview.videoWidth > 0 && preview.videoHeight > 0) {
    return { video: preview, temp: false };
  }
  const tmp = document.createElement('video');
  tmp.muted = true;
  tmp.playsInline = true;
  tmp.srcObject = s.stream;
  await tmp.play().catch(() => {});
  const ready = () => tmp.readyState >= 2 && tmp.videoWidth > 0 && tmp.videoHeight > 0;
  if (!ready()) {
    await new Promise((res) => {
      const timer = setTimeout(res, 1500);
      const done = () => { clearTimeout(timer); res(undefined); };
      tmp.addEventListener('loadeddata', done, { once: true });
      tmp.addEventListener('canplay', done, { once: true });
    });
  }
  if (!ready()) {
    tmp.srcObject = null;
    throw status.fail(status.IoError, 'camera produced no frame');
  }
  return { video: tmp, temp: true };
}

/**
 * Still photo: captures directly from an active, ready `<video>` preview (~15 ms) unless explicit
 * flash (`flash === 1`) or a higher-than-preview photo resolution requires `ImageCapture`. When
 * `ImageCapture` is used, it is raced against `timeoutMs` with instant fallback to the live frame.
 * @param {Status} status
 * @param {Session} s
 * @param {number} quality `0` = browser default (90)
 * @param {HTMLVideoElement | null} preview
 * @param {number} [flash] `CameraFlashMode` (`0` = Off, `1` = On, `2` = Auto)
 * @param {number} [timeoutMs] timeout for `ImageCapture.takePhoto` fallback
 * @returns {Promise<Still>}
 */
export async function takePhoto(status, s, quality, preview, flash = 0, timeoutMs = IMAGE_CAPTURE_TIMEOUT_MS) {
  const q = quality || 90;
  const hasReadyPreview = Boolean(preview && preview.readyState >= 2 && preview.videoWidth > 0 && preview.videoHeight > 0);
  const wantsFlash = flash === 1;
  const previewLong = hasReadyPreview && preview ? Math.max(preview.videoWidth, preview.videoHeight) : 0;
  const previewShort = hasReadyPreview && preview ? Math.min(preview.videoWidth, preview.videoHeight) : 0;
  const maxLong = Math.max(s.maxPhotoW, s.maxPhotoH);
  const maxShort = s.maxPhotoW > 0 && s.maxPhotoH > 0 ? Math.min(s.maxPhotoW, s.maxPhotoH) : 0;
  const wantsHigherRes = Boolean(
    hasReadyPreview && preview
    && ((maxLong > 0 && maxLong > previewLong) || (maxShort > 0 && maxShort > previewShort)),
  );
  if (hasReadyPreview && preview && !wantsFlash && !wantsHigherRes) {
    const fast = await drawStill(preview, preview.videoWidth, preview.videoHeight, s.maxPhotoW, s.maxPhotoH, q, true);
    if (fast) return fast;
  }
  const viaImageCapture = await imageCapturePhoto(s, q, flash, timeoutMs);
  if (viaImageCapture) return viaImageCapture;
  const { video, temp } = await frameSource(s, preview, status);
  try {
    const still = await drawStill(video, video.videoWidth || s.width || 640, video.videoHeight || s.height || 480, s.maxPhotoW, s.maxPhotoH, q, true);
    if (!still) throw status.fail(status.IoError, 'photo encoding failed');
    return still;
  } finally {
    if (temp) {
      video.pause();
      video.srcObject = null;
    }
  }
}

/**
 * Zero-shutter-lag snapshot of the current preview frame (JPEG, no PNG fallback, never resized).
 * @param {Status} status
 * @param {number} quality normalized by the Rust hook (`normalize_snapshot_quality`)
 * @param {HTMLVideoElement} preview a ready preview of the session
 * @returns {Promise<Still>}
 */
export async function takeSnapshot(status, quality, preview) {
  const still = await drawStill(preview, preview.videoWidth, preview.videoHeight, 0, 0, quality, false);
  if (!still) throw status.fail(status.IoError, 'snapshot encoding failed');
  return still;
}

/** @param {boolean} audio */
function pickMime(audio) {
  if (typeof MediaRecorder === 'undefined') return '';
  const list = audio
    ? ['video/webm;codecs=vp9,opus', 'video/webm;codecs=vp8,opus', 'video/mp4;codecs=avc1.42E01E,mp4a.40.2', 'video/webm', 'video/mp4']
    : ['video/webm;codecs=vp9', 'video/webm;codecs=vp8', 'video/mp4;codecs=avc1.42E01E', 'video/mp4;codecs=h264', 'video/webm', 'video/mp4'];
  return list.find((m) => MediaRecorder.isTypeSupported(m)) ?? '';
}

/** Recording time so far, excluding pauses. @param {Session} s */
export const recordedMs = (s) =>
  Math.max(1, Math.round(performance.now() - s.recordingStartMs - s.recordingPausedMs - (s.recordingPauseStart ? performance.now() - s.recordingPauseStart : 0)));

/**
 * Starts `MediaRecorder` on the session (with audio when requested and captured), delivering
 * progress per 250 ms chunk and a recorder error once.
 * @param {Status} status
 * @param {Session} s
 * @param {boolean} enableAudio
 * @param {number} bitrateBps `0` = browser default
 * @param {(durationMs: number, bytes: number) => void} onProgress
 * @param {(err: unknown) => void} onError
 */
export function startRecording(status, s, enableAudio, bitrateBps, onProgress, onError) {
  if (!s.videoTrack || !s.stream) throw status.fail(status.NotFound, 'session has no video track');
  if (typeof MediaRecorder !== 'function') throw status.fail(status.Unsupported, 'MediaRecorder unavailable');
  if (s.recorder || s.stopping) throw status.fail(status.InvalidArg, 'already recording');
  const audio = enableAudio && s.audioTrack !== null;
  const mime = pickMime(audio);
  /** @type {MediaRecorderOptions} */
  const opts = {};
  if (mime) opts.mimeType = mime;
  if (bitrateBps > 0) opts.videoBitsPerSecond = bitrateBps;
  const rec = new MediaRecorder(audio ? s.stream : new MediaStream([s.videoTrack]), opts);
  Object.assign(s, {
    recorder: rec, recorderMime: mime || rec.mimeType || 'video/webm', stopping: false, chunks: [], bytesWritten: 0,
    recordingStartMs: performance.now(), recordingPausedMs: 0, recordingPauseStart: 0, recordingHasAudio: audio,
  });
  rec.ondataavailable = (ev) => {
    if (ev.data.size > 0 && s.recorder === rec) {
      s.chunks.push(ev.data);
      s.bytesWritten += ev.data.size;
      onProgress(recordedMs(s), s.bytesWritten);
    }
  };
  rec.onerror = (ev) => {
    if (s.recorder !== rec) return;
    resetRecorder(s);
    onError(/** @type {{ error?: unknown }} */ (ev).error);
  };
  rec.start(250);
}

/** @param {Session} s */
function resetRecorder(s) {
  s.recorder = null;
  s.chunks = [];
  s.stopping = false;
  s.recordingPauseStart = 0;
}

/**
 * @param {Status} status
 * @param {Session} s
 */
export function pauseRecording(status, s) {
  if (s.recorder?.state !== 'recording') throw status.fail(status.InvalidArg, 'not recording');
  s.recorder.pause();
  s.recordingPauseStart = performance.now();
}

/**
 * @param {Status} status
 * @param {Session} s
 */
export function resumeRecording(status, s) {
  if (s.recorder?.state !== 'paused') throw status.fail(status.InvalidArg, 'not paused');
  s.recorder.resume();
  if (s.recordingPauseStart > 0) s.recordingPausedMs += performance.now() - s.recordingPauseStart;
  s.recordingPauseStart = 0;
}

/**
 * Stops the recorder and resolves the finished container.
 * @param {Status} status
 * @param {Session} s
 * @param {() => HTMLVideoElement | null} preview
 * @returns {Promise<{ blob: Blob, durationMs: number, width: number, height: number, hasAudio: boolean }>}
 */
export function stopRecording(status, s, preview) {
  const rec = s.recorder;
  if (!rec || s.stopping) throw status.fail(status.InvalidArg, 'not recording');
  s.stopping = true;
  return new Promise((resolve, reject) => {
    const finalize = () => {
      const blob = new Blob(s.chunks, { type: s.recorderMime || 'video/webm' });
      const durationMs = recordedMs(s);
      const v = preview();
      const hasAudio = s.recordingHasAudio;
      resetRecorder(s);
      if (!blob.size) reject(status.fail(status.IoError, 'recording produced no data'));
      else resolve({ blob, durationMs, width: v?.videoWidth || s.width || 640, height: v?.videoHeight || s.height || 480, hasAudio });
    };
    rec.onstop = finalize;
    rec.onerror = (ev) => {
      resetRecorder(s);
      reject(status.fromDomError(/** @type {{ error?: unknown }} */ (ev).error, status.IoError));
    };
    if (rec.state === 'inactive') queueMicrotask(finalize);
    else rec.stop();
  });
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
