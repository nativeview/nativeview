// @ts-check
/**
 * Browser implementation of the `Camera` hybrid module (`impl = "host"`), bound to Rust by the
 * generated `nativeview_camera::export_camera_web_host!` glue (ADR-018) and type-checked against
 * the generated `HybridCameraHost` (`web_host_js_typecheck`).
 *
 * One host serves every surface of the page: sessions belong to the surface that opened them
 * (`0n`: none) and only that surface (or the null surface) may drive them. Arguments arrive
 * validated and normalized by the Rust pre-call hooks (`nativeview_camera_web::hooks`): finite /
 * in-range controls, the camera policy's zoom-ramp rate bounds and default snapshot quality, the
 * photo quality bound and the session config's photo bound.
 */

import { Position, State, acquire, browserFormats, newSession, resolveTargets, stopTracks, teardown } from './session.js';
import { Previews } from './previews.js';
import { stopBarcodeScan, syncBarcodeScan } from './barcode.js';
import * as capture from './capture.js';
import * as controls from './controls.js';

/** @typedef {import('../ts/camera_hybrid.generated.js')} Gen */
/** @typedef {import('../ts/camera_hybrid.generated.js').CreateCameraHost} CreateCameraHost */
/** @typedef {import('../ts/camera_hybrid.generated.js').HybridCameraHost} HybridCameraHost */
/** @typedef {import('../ts/camera_hybrid.generated.js').HybridCameraEvents} Events */
/** @typedef {import('../ts/camera_hybrid.generated.js').CameraSessionConfig} CameraSessionConfig */
/** @typedef {import('../ts/camera_hybrid.generated.js').CameraDeviceInfo} CameraDeviceInfo */
/** @typedef {import('../ts/camera_hybrid.generated.js').CapturedPhoto} CapturedPhoto */
/** @typedef {import('./session.js').Session} Session */
/** @typedef {import('./session.js').Status} Status */
/** @typedef {import('./previews.js').Config} Config */
/** @typedef {import('../ts/camera_hybrid.generated.js').CameraPermissionState} CameraPermissionState */
/** @typedef {import('../ts/camera_hybrid.generated.js').CameraInterruptionReason} CameraInterruptionReason */
/** @typedef {Error & { code: number }} StatusError */

/** @type {Gen['CameraPermissionState']} */
const Permission = { NotDetermined: 0, Granted: 1, Denied: 2, Restricted: 3 };
/** @type {Gen['CameraInterruptionReason']} */
const Interruption = { Backgrounded: 0, InUseByAnotherClient: 1, AudioDeviceInUse: 2, SystemPressure: 3, DeviceDisconnected: 4, Unknown: 5 };
/** @type {Gen['CameraLensKind']} */
const Lens = { Wide: 0, UltraWide: 1, Telephoto: 2, Dual: 3, DualWide: 4, Triple: 5, TrueDepth: 6, External: 7, Unknown: 8 };

/** Blob URLs of photos and recordings kept until revoked or evicted (oldest first). */
const KEPT_BLOB_URLS = 64;

/** @param {string} label */
function inferFacing(label) {
  const low = label.toLowerCase();
  if (/front|facetime|selfie|user/.test(low)) return Position.Front;
  if (/back|rear|environment/.test(low)) return Position.Back;
  if (/usb|external|virtual|fake|obs/.test(low)) return Position.External;
  return Position.Unknown;
}

/**
 * @param {string} id
 * @param {string} name
 * @returns {CameraDeviceInfo}
 */
function deviceInfo(id, name) {
  const position = inferFacing(name);
  return {
    id, name, position, lensKind: position === Position.External ? Lens.External : Lens.Wide,
    hasFlash: false, hasTorch: false, isMultiCam: false, minZoom: 1, maxZoom: 1, neutralZoom: 1,
    minExposureBias: 0, maxExposureBias: 0, sensorOrientationDeg: 0, minIso: 0, maxIso: 0,
    minExposureDurationNs: 0n, maxExposureDurationNs: 0n, supportsManual3a: false,
    supportsWbGains: false, supportsRaw: false, virtualSwitchOverZoomFactors: [],
  };
}

/** @implements {HybridCameraHost} */
class WebCameraHost {
  /**
   * @param {Events} events
   * @param {Status} status
   * @param {Config} config
   */
  constructor(events, status, config) {
    this.events = events;
    this.status = status;
    /** @type {Map<number, Session>} */
    this.sessions = new Map();
    /** @type {Map<number, { owner: bigint, sessionId: number, cancelled: boolean }>} */
    this.pending = new Map();
    /** @type {CameraDeviceInfo[]} */
    this.devices = [];
    /** @type {string[]} */
    this.blobUrls = [];
    this.nextSessionId = 1;
    /** @type {{ camera: CameraPermissionState, microphone: CameraPermissionState }} */
    this.perm = { camera: Permission.NotDetermined, microphone: Permission.NotDetermined };
    /** @type {Set<string>} */
    this.permProbed = new Set();
    this.previews = new Previews(config, (id) => this.sessions.get(id));
    /** @type {Array<() => void>} */
    this.cleanups = [];
    /** Thrown for every unknown or foreign session: built once (an `Error` captures a stack, ~4 µs). */
    this.noSession = status.fail(status.NotFound, 'no such camera session');
    this.acquireCtx = {
      status,
      /** @param {Session} s */
      live: (s) => this.sessions.get(s.id) === s,
      /** @param {Session} s @param {'ended' | 'mute' | 'unmute'} kind */
      onTrack: (s, kind) => this.onTrack(s, kind),
    };
    const md = this.mediaDevices();
    this.listen(md, 'devicechange', () => {
      this.refreshDevices();
      this.events.deviceListChanged(0n);
    });
    this.listen(typeof document !== 'undefined' ? document : null, 'visibilitychange', () => this.onHidden());
    this.listen(typeof window !== 'undefined' ? window : null, 'pagehide', () => {
      for (const s of [...this.sessions.values()]) this.close(s);
    });
    this.refreshDevices();
  }

  /**
   * @param {EventTarget | null} target
   * @param {string} type
   * @param {() => void} fn
   */
  listen(target, type, fn) {
    if (!target) return;
    target.addEventListener(type, fn);
    this.cleanups.push(() => target.removeEventListener(type, fn));
  }

  mediaDevices() {
    return typeof navigator !== 'undefined' && navigator.mediaDevices ? navigator.mediaDevices : null;
  }

  /** `getUserMedia`, or `Unsupported`. */
  gum() {
    const md = this.mediaDevices();
    if (!md || typeof md.getUserMedia !== 'function') throw this.status.fail(this.status.Unsupported, 'getUserMedia unavailable');
    return md;
  }

  refreshDevices() {
    this.mediaDevices()?.enumerateDevices().then((list) => {
      let i = 0;
      this.devices = list.filter((d) => d.kind === 'videoinput').map((d) => {
        i += 1;
        const id = d.deviceId || `web-cam-${i}`;
        return deviceInfo(id, d.label || `Camera ${i}`);
      });
    }, () => {});
  }

  /**
   * The session `sessionId` when `surface` may drive it (its owner, or either side null).
   * @param {bigint} surface
   * @param {number} sessionId
   */
  owned(surface, sessionId) {
    return this.status.ownedSession(this.sessions, surface, sessionId, this.noSession);
  }

  /**
   * Runs async `op` as request `requestId` of session `sessionId`: closing the session, the
   * owner's teardown or `cancel(requestId)` make it fail `Cancelled`; browser errors map through
   * `status.fromDomError`.
   * @template T
   * @param {number} requestId
   * @param {bigint} owner
   * @param {number} sessionId
   * @param {(cancelled: () => boolean) => Promise<T>} op
   * @returns {Promise<T>}
   */
  async request(requestId, owner, sessionId, op) {
    const entry = { owner, sessionId, cancelled: false };
    this.pending.set(requestId, entry);
    const cancelled = () => entry.cancelled;
    try {
      const value = await op(cancelled);
      if (entry.cancelled) throw this.status.fail(this.status.Cancelled, 'cancelled');
      return value;
    } catch (err) {
      throw this.statusError(err);
    } finally {
      this.pending.delete(requestId);
    }
  }

  /**
   * A thrown host status error as is, a browser error mapped.
   * @param {unknown} err
   * @returns {StatusError}
   */
  statusError(err) {
    const code = /** @type {{ code?: unknown }} */ (err)?.code;
    return typeof code === 'number' && code < 0 ? /** @type {StatusError} */ (err) : this.status.fromDomError(err, this.status.IoError);
  }

  /** @param {Session} s */
  emitState(s) {
    if (s.owner !== 0n) this.events.sessionStateChanged(s.owner, s.id, s.state);
  }

  /** @param {Session} s */
  syncBarcode(s) {
    syncBarcodeScan(s, (id) => this.previews.ready(id), (sess, barcode) => {
      if (sess.owner !== 0n) this.events.barcodeDetected(sess.owner, barcode);
    });
  }

  /**
   * @param {Session} s
   * @param {boolean} active
   */
  setActiveState(s, active) {
    s.active = active;
    s.state = active ? State.Active : State.Ready;
    for (const t of s.stream?.getTracks() ?? []) t.enabled = active;
    this.previews.rebind(s.id);
    this.syncBarcode(s);
  }

  /**
   * @param {Session} s
   * @param {CameraInterruptionReason} reason
   * @param {boolean} stateEvent
   */
  interrupt(s, reason, stateEvent) {
    s.active = false;
    s.state = State.Interrupted;
    stopBarcodeScan(s);
    if (s.owner === 0n) return;
    this.events.interrupted(s.owner, s.id, reason);
    if (stateEvent) this.emitState(s);
  }

  /**
   * @param {Session} s
   * @param {'ended' | 'mute' | 'unmute'} kind
   */
  onTrack(s, kind) {
    if (this.sessions.get(s.id) !== s) return;
    if (kind === 'ended') this.interrupt(s, Interruption.DeviceDisconnected, true);
    else if (kind === 'mute') this.interrupt(s, Interruption.InUseByAnotherClient, false);
    else {
      s.active = true;
      s.state = State.Active;
      this.syncBarcode(s);
      this.emitState(s);
    }
  }

  /** A hidden page pauses recordings and disables every active session's tracks. */
  onHidden() {
    if (!document.hidden) return;
    for (const s of this.sessions.values()) {
      if (!s.active) continue;
      if (s.recorder?.state === 'recording') {
        s.recorder.pause();
        s.recordingPauseStart = performance.now();
      }
      this.setActiveState(s, false);
      this.interrupt(s, Interruption.Backgrounded, true);
    }
  }

  /** Ends `s`: its pending requests fail `Cancelled`, its tracks stop, its previews release. @param {Session} s */
  close(s) {
    for (const op of this.pending.values()) if (op.sessionId === s.id) op.cancelled = true;
    this.sessions.delete(s.id);
    teardown(s);
    this.previews.rebind(s.id);
    s.state = State.Closed;
    this.emitState(s);
  }

  /** @param {Blob} blob */
  blobUrl(blob) {
    const url = URL.createObjectURL(blob);
    this.blobUrls.push(url);
    while (this.blobUrls.length > KEPT_BLOB_URLS) URL.revokeObjectURL(/** @type {string} */ (this.blobUrls.shift()));
    return url;
  }

  /** @param {bigint} _surface */
  capabilities(_surface) {
    const md = this.mediaDevices();
    const hasCamera = Boolean(md && typeof md.getUserMedia === 'function');
    const torch = [...this.sessions.values()].some((s) => Boolean(/** @type {{ torch?: boolean }} */ (s.videoTrack?.getCapabilities?.() ?? {}).torch));
    return {
      hasCamera, supportsPhoto: hasCamera, supportsVideoRecording: hasCamera && typeof MediaRecorder === 'function',
      supportsTorch: hasCamera && torch, supportsMultiCam: this.devices.length > 1, supportsHdr: false,
      supportsRaw: false, maxConcurrentSessions: hasCamera ? 4 : 0,
    };
  }

  /**
   * Caches `navigator.permissions` state for `name` and follows its changes.
   * @param {'camera' | 'microphone'} name
   */
  probePermission(name) {
    if (this.permProbed.has(name) || typeof navigator === 'undefined' || !navigator.permissions?.query) return;
    this.permProbed.add(name);
    navigator.permissions.query({ name: /** @type {PermissionName} */ (name) }).then((st) => {
      const sync = () => { this.perm[name] = st.state === 'granted' ? Permission.Granted : st.state === 'denied' ? Permission.Denied : Permission.NotDetermined; };
      sync();
      st.onchange = sync;
    }, () => {});
  }

  /**
   * @param {bigint} _surface
   * @param {boolean} includeAudio
   */
  checkPermission(_surface, includeAudio) {
    this.probePermission('camera');
    if (!includeAudio) return this.perm.camera;
    this.probePermission('microphone');
    const { camera, microphone } = this.perm;
    if (camera === Permission.Denied || microphone === Permission.Denied) return Permission.Denied;
    return camera === Permission.Granted && microphone === Permission.Granted ? Permission.Granted : Permission.NotDetermined;
  }

  /**
   * Prompts through `getUserMedia` (the stream stops at once); a refusal resolves `Denied`.
   * @param {bigint} surface
   * @param {boolean} includeAudio
   * @param {number} requestId
   */
  requestPermission(surface, includeAudio, requestId) {
    const md = this.gum();
    return this.request(requestId, surface, 0, async () => {
      try {
        stopTracks(await md.getUserMedia({ video: true, audio: includeAudio }));
      } catch (err) {
        if (this.status.fromDomError(err, this.status.IoError).code !== this.status.PermissionDenied) throw err;
        this.perm.camera = Permission.Denied;
        return Permission.Denied;
      }
      this.perm.camera = Permission.Granted;
      if (includeAudio) this.perm.microphone = Permission.Granted;
      this.refreshDevices();
      return Permission.Granted;
    });
  }

  /** @param {bigint} _surface */
  listDevices(_surface) {
    return this.devices;
  }

  /**
   * The browser presets, plus the negotiated format of a live session on `deviceId` (`''`: any).
   * @param {bigint} _surface
   * @param {string} deviceId
   */
  listFormats(_surface, deviceId) {
    const live = [...this.sessions.values()].find((s) => !deviceId || s.deviceId === deviceId) ?? null;
    if (deviceId && !live && !this.devices.some((d) => d.id === deviceId)) {
      throw this.status.fail(this.status.NotFound, `unknown camera ${deviceId}`);
    }
    return browserFormats(live);
  }

  /**
   * @param {Session} s
   * @param {boolean} reconfigure
   * @param {CameraSessionConfig} config
   * @param {number} requestId
   * @param {bigint} surface
   */
  start(s, reconfigure, config, requestId, surface) {
    // Rust pre-call hook: `validate_web_session_config` (photo bound non-zero).
    const targets = resolveTargets(this.status, config, reconfigure ? s : null);
    this.gum();
    return this.request(requestId, s.owner || surface, s.id, async (cancelled) => {
      try {
        if (!(await acquire(this.acquireCtx, s, reconfigure, config, targets, cancelled))) {
          throw this.status.fail(this.status.Cancelled, 'cancelled');
        }
      } catch (err) {
        if (this.statusError(err).code === this.status.PermissionDenied) this.perm.camera = Permission.Denied;
        throw err;
      }
      this.perm.camera = Permission.Granted;
      if (config.enableAudio) this.perm.microphone = Permission.Granted;
      if (s.owner === 0n) s.owner = surface;
      s.barcodeScan = config.barcodeScan ?? null;
      this.sessions.set(s.id, s);
      this.setActiveState(s, config.active);
      this.refreshDevices();
      this.emitState(s);
    });
  }

  /**
   * @param {bigint} surface
   * @param {CameraSessionConfig} config
   * @param {number} requestId
   */
  async openSession(surface, config, requestId) {
    const s = newSession(this.nextSessionId, surface, config.deviceId);
    this.nextSessionId = (this.nextSessionId % 0xffff_ffff) + 1;
    await this.start(s, false, config, requestId, surface);
    return s.id;
  }

  /**
   * @param {bigint} surface
   * @param {number} sessionId
   * @param {CameraSessionConfig} config
   * @param {number} requestId
   */
  configureSession(surface, sessionId, config, requestId) {
    return this.start(this.owned(surface, sessionId), true, config, requestId, surface);
  }

  /**
   * @param {bigint} surface
   * @param {number} sessionId
   * @param {boolean} active
   */
  setActive(surface, sessionId, active) {
    const s = this.owned(surface, sessionId);
    this.setActiveState(s, active);
    this.emitState(s);
  }

  /**
   * @param {bigint} surface
   * @param {number} sessionId
   */
  closeSession(surface, sessionId) {
    this.close(this.owned(surface, sessionId));
  }

  // Controls: the Rust pre-call hooks reject non-finite / out-of-range values and clamp the ramp rate.

  /** @param {bigint} surface @param {number} sessionId @param {number} zoom */
  setZoom(surface, sessionId, zoom) {
    controls.setZoom(this.owned(surface, sessionId), this.status, zoom);
  }

  /** @param {bigint} surface @param {number} sessionId @param {number} mode `CameraTorchMode` */
  setTorch(surface, sessionId, mode) {
    controls.setTorch(this.owned(surface, sessionId), this.status, mode !== 0);
  }

  /** @param {bigint} surface @param {number} sessionId @param {number} x @param {number} y */
  focusPoint(surface, sessionId, x, y) {
    controls.focusPoint(this.owned(surface, sessionId), this.status, x, y);
  }

  /** @param {bigint} surface @param {number} sessionId @param {number} ev */
  setExposureBias(surface, sessionId, ev) {
    controls.setExposureBias(this.owned(surface, sessionId), this.status, ev);
  }

  /** @param {bigint} surface @param {number} sessionId @param {number} zoom @param {number} rate */
  rampZoom(surface, sessionId, zoom, rate) {
    controls.rampZoom(this.owned(surface, sessionId), this.status, zoom, rate);
  }

  /** @param {bigint} surface @param {number} sessionId */
  cancelZoomRamp(surface, sessionId) {
    const s = this.owned(surface, sessionId);
    if (!s.videoTrack) throw this.status.fail(this.status.NotFound, 'session has no video track');
    controls.cancelZoomRamp(s);
  }

  /** @param {bigint} surface @param {number} sessionId @param {number} iso @param {bigint} durationNs */
  setManualExposure(surface, sessionId, iso, durationNs) {
    controls.setManualExposure(this.owned(surface, sessionId), this.status, iso, Number(durationNs) / 100_000);
  }

  /** @param {bigint} surface @param {number} sessionId @param {number} mode @param {number} temperatureK @param {number} _tint */
  setWhiteBalance(surface, sessionId, mode, temperatureK, _tint) {
    controls.setWhiteBalance(this.owned(surface, sessionId), this.status, mode, temperatureK);
  }

  /** @param {bigint} surface @param {number} sessionId @param {boolean} af @param {boolean} ae @param {boolean} awb */
  set3aLock(surface, sessionId, af, ae, awb) {
    controls.set3aLock(this.owned(surface, sessionId), this.status, af, ae, awb);
  }

  /**
   * @param {Session} s
   * @param {capture.Still} still
   * @returns {CapturedPhoto}
   */
  photo(s, still) {
    const ms = Math.max(1, Math.round(performance.timeOrigin + performance.now()));
    return {
      filePath: this.blobUrl(still.blob), width: still.width, height: still.height, orientationDeg: 0,
      isMirrored: s.isFront, timestampNs: BigInt(ms) * 1_000_000n, rawFilePath: null, iso: 0,
      exposureDurationNs: 0n, apertureFNumber: 0, focalLengthMm: 0,
    };
  }

  /**
   * Browsers encode JPEG only (`Unsupported` for HEIF / RAW).
   * @param {Session} s
   * @param {number} format `PhotoCaptureFormat`
   */
  stillTarget(s, format) {
    if (format !== 0) throw this.status.fail(this.status.Unsupported, 'browsers capture JPEG only');
    if (!s.videoTrack) throw this.status.fail(this.status.NotFound, 'session has no video track');
  }

  /**
   * @param {bigint} surface
   * @param {number} sessionId
   * @param {import('../ts/camera_hybrid.generated.js').PhotoCaptureOptions} opts
   * @param {number} requestId
   */
  takePhoto(surface, sessionId, opts, requestId) {
    // Rust pre-call hook: `quality <= 100`.
    const s = this.owned(surface, sessionId);
    this.stillTarget(s, opts.format);
    return this.request(requestId, s.owner || surface, s.id, async () =>
      this.photo(s, await capture.takePhoto(this.status, s, opts.quality, this.previews.ready(s.id), opts.flash)));
  }

  /**
   * @param {bigint} surface
   * @param {number} sessionId
   * @param {import('../ts/camera_hybrid.generated.js').SnapshotOptions} opts
   * @param {number} requestId
   */
  takeSnapshot(surface, sessionId, opts, requestId) {
    // Rust pre-call hook: `normalize_snapshot_quality`.
    const s = this.owned(surface, sessionId);
    const preview = s.active ? this.previews.ready(s.id) : null;
    if (!preview) throw this.status.fail(this.status.NotFound, 'no active, decoding preview');
    this.stillTarget(s, opts.format);
    return this.request(requestId, s.owner || surface, s.id, async () =>
      this.photo(s, await capture.takeSnapshot(this.status, opts.quality, preview)));
  }

  /**
   * @param {bigint} surface
   * @param {number} sessionId
   * @param {import('../ts/camera_hybrid.generated.js').RecordingOptions} opts
   * @param {number} _requestId
   */
  startRecording(surface, sessionId, opts, _requestId) {
    const s = this.owned(surface, sessionId);
    capture.startRecording(this.status, s, opts.enableAudio, opts.videoBitrateBps,
      (ms, bytes) => { if (s.owner !== 0n) this.events.recordingProgress(s.owner, s.id, BigInt(ms), BigInt(bytes)); },
      (err) => {
        if (s.owner === 0n) return;
        const e = /** @type {Error & { code: number }} */ (this.status.fromDomError(err, this.status.IoError));
        this.events.error(s.owner, s.id, -e.code, /** @type {{ name?: string }} */ (err)?.name || e.message);
      });
  }

  /** @param {bigint} surface @param {number} sessionId */
  pauseRecording(surface, sessionId) {
    capture.pauseRecording(this.status, this.owned(surface, sessionId));
  }

  /** @param {bigint} surface @param {number} sessionId */
  resumeRecording(surface, sessionId) {
    capture.resumeRecording(this.status, this.owned(surface, sessionId));
  }

  /**
   * @param {bigint} surface
   * @param {number} sessionId
   * @param {number} requestId
   */
  stopRecording(surface, sessionId, requestId) {
    const s = this.owned(surface, sessionId);
    const done = capture.stopRecording(this.status, s, () => this.previews.ready(s.id));
    return this.request(requestId, s.owner || surface, s.id, async () => {
      const v = await done;
      return { filePath: this.blobUrl(v.blob), durationMs: BigInt(v.durationMs), bytesWritten: BigInt(v.blob.size), width: v.width, height: v.height, hasAudio: v.hasAudio };
    });
  }

  /** Browsers expose no OS video effects. @param {bigint} surface @param {number} sessionId */
  getVideoEffects(surface, sessionId) {
    if (sessionId !== 0) this.owned(surface, sessionId);
    return {
      centerStageSupported: false, centerStageEnabled: false, centerStageActive: false,
      portraitSupported: false, portraitEnabled: false, portraitActive: false, portraitAperture: 0,
      portraitApertureMin: 0, portraitApertureMax: 0, studioLightSupported: false,
      studioLightEnabled: false, studioLightActive: false, studioLightIntensity: 0,
      backgroundReplacementSupported: false, backgroundReplacementEnabled: false,
      backgroundReplacementActive: false, backgroundReplacementUrl: '', reactionsSupported: false,
      reactionsEnabled: false, reactionGesturesEnabled: false, canPerformReactions: false,
      canControlEffectsInApp: false, supportsSystemEffectsUi: false, availableReactions: [],
    };
  }

  /** @returns {never} */
  noEffects() {
    throw this.status.fail(this.status.Unsupported, 'browsers expose no OS video effects');
  }

  setVideoEffectEnabled() { this.noEffects(); }
  setVideoEffectIntensity() { this.noEffects(); }
  setBackgroundReplacementUrl() { this.noEffects(); }
  performReaction() { this.noEffects(); }
  showSystemVideoEffectsUi() { this.noEffects(); }

  /** @param {number} requestId */
  cancel(requestId) {
    const op = this.pending.get(requestId);
    if (op) op.cancelled = true;
  }

  /** @param {bigint} surface */
  onSurfaceTeardown(surface) {
    for (const op of this.pending.values()) if (op.owner === surface) op.cancelled = true;
    for (const s of [...this.sessions.values()]) if (s.owner === surface) this.close(s);
  }

  dispose() {
    for (const off of this.cleanups.splice(0)) off();
    for (const op of this.pending.values()) op.cancelled = true;
    for (const s of [...this.sessions.values()]) this.close(s);
    this.previews.dispose();
    for (const url of this.blobUrls.splice(0)) URL.revokeObjectURL(url);
  }
}

/** @type {CreateCameraHost} */
export const createCameraHost = (events, status, config) => new WebCameraHost(events, status, config);
