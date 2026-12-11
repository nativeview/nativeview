// @ts-check
/**
 * Capture sessions of the browser camera host: the session record, browser format presets and
 * `getUserMedia` target resolution, opening / reconfiguring a `MediaStream` (in-place
 * `applyConstraints` when the device and audio stay, else a full re-acquire), and teardown.
 *
 * Format presets and target resolution live here, not in the Rust pre-call hooks: they read the
 * live session (its negotiated resolution is format `1`), which only this host holds.
 */

/** @typedef {import('../ts/camera_hybrid.generated.js')} Gen */
/** @typedef {Parameters<import('../ts/camera_hybrid.generated.js').CreateCameraHost>[1]} Status */
/** @typedef {import('../ts/camera_hybrid.generated.js').CameraSessionConfig} CameraSessionConfig */
/** @typedef {import('../ts/camera_hybrid.generated.js').CameraFormatInfo} CameraFormatInfo */
/** @typedef {import('../ts/camera_hybrid.generated.js').CameraSessionState} CameraSessionState */
/** @typedef {import('../ts/camera_hybrid.generated.js').BarcodeScanConfig} BarcodeScanConfig */

/** @type {Gen['CameraPosition']} */
export const Position = { Back: 0, Front: 1, External: 2, Unknown: 3 };
/** @type {Gen['CameraSessionState']} */
export const State = { Idle: 0, Ready: 1, Active: 2, Interrupted: 3, Closed: 4 };
/** @type {Gen['CameraConstraintKind']} */
const ConstraintKind = { PhotoResolution: 0, VideoResolution: 1, Fps: 2, VideoHdr: 3, PhotoHdr: 4, Stabilization: 5, LowLightBoost: 6 };

/**
 * One open session. `owner` is the surface that opened it (`0n`: none); `stream` is `null` after
 * a failed re-acquire left the session interrupted.
 * @typedef {{
 *   id: number, owner: bigint, stream: MediaStream | null,
 *   videoTrack: MediaStreamTrack | null, audioTrack: MediaStreamTrack | null,
 *   deviceId: string, audioEnabled: boolean, width: number, height: number, fps: number,
 *   isFront: boolean, maxPhotoW: number, maxPhotoH: number, active: boolean, state: CameraSessionState,
 *   untrack: (() => void) | null, zoomRampCancel: (() => void) | null,
 *   recorder: MediaRecorder | null, recorderMime: string, stopping: boolean, chunks: Blob[],
 *   bytesWritten: number, recordingStartMs: number, recordingPausedMs: number,
 *   recordingPauseStart: number, recordingHasAudio: boolean,
 *   barcodeScan: BarcodeScanConfig | null, barcodeStop: (() => void) | null,
 * }} Session
 */

/**
 * @typedef {{ videoW: number, videoH: number, fps: number, maxPhotoW: number, maxPhotoH: number }} Targets
 */

/** @type {ReadonlyArray<readonly [number, number, number]>} `[formatId, width, height]` */
const PRESETS = [[10, 1920, 1080], [11, 1280, 720], [12, 640, 480]];

/**
 * @param {number} formatId
 * @param {number} w
 * @param {number} h
 * @param {number} maxFps
 * @returns {CameraFormatInfo}
 */
const format = (formatId, w, h, maxFps) => ({
  formatId, photoWidth: w, photoHeight: h, videoWidth: w, videoHeight: h, minFps: 15, maxFps,
  supportsVideoHdr: false, supportsPhotoHdr: false, supportsLowLightBoost: false,
  pixelFormat: 1, supportedStabilization: [0], supportedPhotoDimensions: [{ width: w, height: h }],
});

/**
 * The browser presets (`10` = 1080p, `11` = 720p, `12` = 480p), plus format `1` when `live`
 * negotiated a resolution no preset has.
 * @param {Session | null} live
 * @returns {CameraFormatInfo[]}
 */
export function browserFormats(live) {
  const out = [];
  const fps = live ? Math.max(live.fps, 30) : 30;
  if (live && live.width > 0 && live.height > 0 && !PRESETS.some(([, w, h]) => w === live.width && h === live.height)) {
    out.push(format(1, live.width, live.height, fps));
  }
  for (const [id, w, h] of PRESETS) out.push(format(id, w, h, live && live.width === w && live.height === h ? fps : 30));
  return out;
}

/**
 * `getUserMedia` ideal video size / FPS and the still-photo bound of `config`: an explicit format
 * (`NotFound` when unknown), else the first video / photo resolution and FPS constraints, else the
 * photo bound, else 1080p.
 * @param {Status} status
 * @param {CameraSessionConfig} config
 * @param {Session | null} live
 * @returns {Targets}
 */
export function resolveTargets(status, config, live) {
  let videoW = 0, videoH = 0, photoW = 0, photoH = 0;
  let fps = Number.isFinite(config.targetFps) && config.targetFps > 0 ? config.targetFps : 0;
  if (config.formatId !== null) {
    const f = browserFormats(live).find((x) => x.formatId === config.formatId);
    if (!f) throw status.fail(status.NotFound, `unknown format ${config.formatId}`);
    videoW = f.videoWidth;
    videoH = f.videoHeight;
    if (fps === 0) fps = f.maxFps;
  } else {
    for (const c of config.constraints) {
      const sized = c.targetWidth > 0 && c.targetHeight > 0;
      if (c.kind === ConstraintKind.VideoResolution && videoW === 0 && sized) [videoW, videoH] = [c.targetWidth, c.targetHeight];
      else if (c.kind === ConstraintKind.PhotoResolution && photoW === 0 && sized) [photoW, photoH] = [c.targetWidth, c.targetHeight];
      else if (c.kind === ConstraintKind.Fps && fps === 0 && Number.isFinite(c.targetFps) && c.targetFps > 0) fps = c.targetFps;
    }
  }
  const max = config.maxPhotoDimensions;
  const [maxPhotoW, maxPhotoH] = max ? [max.width, max.height] : [photoW, photoH];
  if (videoW === 0 || videoH === 0) {
    if (photoW > 0 && photoH > 0) [videoW, videoH] = [photoW, photoH];
    else if (max) [videoW, videoH] = [max.width, max.height];
    else [videoW, videoH] = [1920, 1080];
  }
  return { videoW, videoH, fps, maxPhotoW, maxPhotoH };
}

/**
 * @param {string} deviceId
 * @param {number} position
 * @param {Targets} t
 */
function videoConstraints(deviceId, position, t) {
  /** @type {MediaTrackConstraints} */
  const v = {};
  if (deviceId) v.deviceId = { ideal: deviceId };
  else if (position === Position.Front) v.facingMode = { ideal: 'user' };
  else if (position === Position.Back) v.facingMode = { ideal: 'environment' };
  if (t.videoW > 0) v.width = { ideal: t.videoW };
  if (t.videoH > 0) v.height = { ideal: t.videoH };
  if (t.fps > 0) v.frameRate = { ideal: t.fps };
  return v;
}

/** @param {MediaStream | null} stream */
export function stopTracks(stream) {
  for (const t of stream?.getTracks() ?? []) t.stop();
}

/**
 * Reads the negotiated settings of `vt` into `s`.
 * @param {Session} s
 * @param {MediaStreamTrack | null} vt
 * @param {number} position the requested `CameraPosition`
 */
function readSettings(s, vt, position) {
  const st = vt?.getSettings() ?? {};
  s.width = Number(st.width) || 640;
  s.height = Number(st.height) || 480;
  s.fps = Number(st.frameRate) || 30;
  const facing = String(st.facingMode ?? '');
  s.isFront = facing === 'user' || (facing === '' && position === Position.Front);
  s.deviceId = String(st.deviceId || s.deviceId || '');
}

/** Stops the session's zoom ramp, recorder, track listeners and tracks; the record stays. @param {Session} s */
export function teardown(s) {
  s.barcodeStop?.();
  s.barcodeStop = null;
  s.zoomRampCancel?.();
  s.zoomRampCancel = null;
  const rec = s.recorder;
  if (rec) {
    rec.ondataavailable = null;
    rec.onstop = null;
    rec.onerror = null;
    if (rec.state !== 'inactive') rec.stop();
  }
  s.recorder = null;
  s.chunks = [];
  s.stopping = false;
  s.untrack?.();
  s.untrack = null;
  stopTracks(s.stream);
  s.stream = null;
  s.videoTrack = null;
  s.audioTrack = null;
}

/**
 * @param {number} id
 * @param {bigint} owner
 * @param {string} deviceId
 * @returns {Session}
 */
export const newSession = (id, owner, deviceId) => ({
  id, owner, stream: null, videoTrack: null, audioTrack: null, deviceId, audioEnabled: false,
  width: 0, height: 0, fps: 0, isFront: false, maxPhotoW: 0, maxPhotoH: 0, active: false,
  state: State.Idle, untrack: null, zoomRampCancel: null, recorder: null, recorderMime: '',
  stopping: false, chunks: [], bytesWritten: 0, recordingStartMs: 0, recordingPausedMs: 0,
  recordingPauseStart: 0, recordingHasAudio: false, barcodeScan: null, barcodeStop: null,
});

/**
 * What `acquire` needs from the host.
 * @typedef {{
 *   status: Status,
 *   live(s: Session): boolean,
 *   onTrack(s: Session, kind: 'ended' | 'mute' | 'unmute'): void,
 * }} AcquireCtx
 */

/**
 * Opens (`prev === null`) or reconfigures `s` per `config` / `t`. Keeps the stream and applies
 * new constraints in place when the device and audio stay; otherwise stops the old tracks first
 * (exclusive cameras fail `NotReadableError` while held) and acquires a new stream. Resolves
 * `false` when the request was cancelled or the session closed meanwhile (the new stream is
 * stopped), `true` once `s` is live.
 * @param {AcquireCtx} ctx
 * @param {Session} s
 * @param {boolean} reconfigure
 * @param {CameraSessionConfig} config
 * @param {Targets} t
 * @param {() => boolean} cancelled
 */
export async function acquire(ctx, s, reconfigure, config, t, cancelled) {
  const pos = config.position;
  const vt = s.videoTrack;
  const sameFacing = pos === Position.Back ? !s.isFront : pos === Position.Front ? s.isFront : true;
  const sameDevice = config.deviceId ? config.deviceId === s.deviceId : sameFacing;
  if (reconfigure && vt && vt.readyState === 'live' && sameDevice && config.enableAudio === s.audioEnabled) {
    try {
      await vt.applyConstraints(videoConstraints('', pos, t));
      if (cancelled() || !ctx.live(s)) return false;
      readSettings(s, vt, pos);
      s.maxPhotoW = t.maxPhotoW;
      s.maxPhotoH = t.maxPhotoH;
      return true;
    } catch (_) {
      // The device rejected the new constraints in place: re-acquire below.
    }
  }
  if (reconfigure) teardown(s);
  /** @type {MediaStream} */
  let stream;
  try {
    stream = await navigator.mediaDevices.getUserMedia({
      video: videoConstraints(config.deviceId, pos, t),
      audio: config.enableAudio,
    });
  } catch (err) {
    // The old tracks are gone: the session stays, interrupted, until it is closed.
    if (reconfigure && ctx.live(s) && !cancelled()) ctx.onTrack(s, 'ended');
    throw err;
  }
  if (cancelled() || (reconfigure && !ctx.live(s))) {
    stopTracks(stream);
    return false;
  }
  s.stream = stream;
  s.videoTrack = stream.getVideoTracks()[0] ?? null;
  s.audioTrack = stream.getAudioTracks()[0] ?? null;
  s.audioEnabled = config.enableAudio;
  s.deviceId = config.deviceId;
  s.maxPhotoW = t.maxPhotoW;
  s.maxPhotoH = t.maxPhotoH;
  readSettings(s, s.videoTrack, pos);
  const track = s.videoTrack;
  if (track) {
    /** @type {Array<['ended' | 'mute' | 'unmute', () => void]>} */
    const listeners = [['ended', () => ctx.onTrack(s, 'ended')], ['mute', () => ctx.onTrack(s, 'mute')], ['unmute', () => ctx.onTrack(s, 'unmute')]];
    for (const [kind, fn] of listeners) track.addEventListener(kind, fn);
    s.untrack = () => { for (const [kind, fn] of listeners) track.removeEventListener(kind, fn); };
  }
  return true;
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
