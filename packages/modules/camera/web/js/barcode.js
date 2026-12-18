// @ts-check
/**
 * Browser `BarcodeDetector` live scanner for `WebCameraHost`.
 *
 * Feature-detects `globalThis.BarcodeDetector` (graceful no-op when the browser does not expose
 * the Shape Detection API), polls the active `<video>` element without overlapping `detect()`
 * promises, throttles repeated `(format, value)` detections by `BarcodeScanConfig.throttleMs`
 * (defaulting `0` to `CAMERA_DEFAULT_BARCODE_THROTTLE_MS`), normalizes `boundingBox` into
 * `[0.0, 1.0]` sensor coordinates, and emits `barcode_detected`.
 */

import { NvCameraBarcodePolicy } from './nv_camera_barcode_policy.generated.js';

/** @typedef {import('../ts/camera_hybrid.generated.js').BarcodeFormat} BarcodeFormat */
/** @typedef {import('../ts/camera_hybrid.generated.js').BarcodeScanConfig} BarcodeScanConfig */
/** @typedef {import('../ts/camera_hybrid.generated.js').BarcodeDetected} BarcodeDetected */
/** @typedef {import('./session.js').Session} Session */

/** @type {Readonly<Record<number, string>>} */
const FORMAT_TO_WEB = Object.freeze({
  0: 'qr_code',
  1: 'aztec',
  2: 'data_matrix',
  3: 'ean_13',
  4: 'ean_8',
  5: 'upc_a',
  6: 'upc_e',
  7: 'code_128',
  8: 'code_39',
  9: 'pdf417',
});

/** @type {Readonly<Record<string, BarcodeFormat>>} */
const WEB_TO_FORMAT = Object.freeze({
  qr_code: 0,
  aztec: 1,
  data_matrix: 2,
  ean_13: 3,
  ean_8: 4,
  upc_a: 5,
  upc_e: 6,
  code_128: 7,
  code_39: 8,
  pdf417: 9,
});

const MAX_THROTTLE_ENTRIES = 64;

/**
 * @param {number} v
 * @param {number} lo
 * @param {number} hi
 */
function clamp(v, lo, hi) {
  if (!Number.isFinite(v)) return lo;
  return v < lo ? lo : v > hi ? hi : v;
}

/**
 * Truncates `value` to at most `CAMERA_MAX_BARCODE_VALUE_BYTES` UTF-8 bytes without splitting a
 * surrogate pair or multi-byte code point.
 * @param {string} value
 */
function truncateUtf8(value) {
  const maxBytes = NvCameraBarcodePolicy.cameraMaxBarcodeValueBytes;
  if (value.length * 3 <= maxBytes) return value;
  const enc = typeof TextEncoder !== 'undefined' ? new TextEncoder() : null;
  if (!enc) return value.slice(0, maxBytes);
  if (enc.encode(value).byteLength <= maxBytes) return value;
  let bytes = 0;
  let out = '';
  for (const ch of value) {
    const n = enc.encode(ch).byteLength;
    if (bytes + n > maxBytes) break;
    bytes += n;
    out += ch;
  }
  return out;
}

/**
 * @typedef {{
 *   timer: ReturnType<typeof setTimeout> | null,
 *   inFlight: boolean,
 *   stopped: boolean,
 *   recent: Map<string, number>,
 * }} ScanHandle
 */

/**
 * @typedef {{
 *   rawValue?: string,
 *   format?: string,
 *   boundingBox?: { x: number, y: number, width: number, height: number },
 * }} WebDetectedBarcode
 */

/**
 * @typedef {{
 *   detect(source: HTMLVideoElement): Promise<WebDetectedBarcode[]>,
 * }} WebBarcodeDetector
 */

/**
 * @typedef {new (opts?: { formats?: string[] }) => WebBarcodeDetector} WebBarcodeDetectorCtor
 */

/** Stops any running barcode scan loop on `s`. @param {Session} s */
export function stopBarcodeScan(s) {
  if (!s.barcodeStop) return;
  const stop = s.barcodeStop;
  s.barcodeStop = null;
  stop();
}

/**
 * Starts, updates, or stops `BarcodeDetector` scanning on `s` according to `s.active` and
 * `s.barcodeScan`. Graceful no-op when `BarcodeDetector` is unavailable in the browser.
 * @param {Session} s
 * @param {(sessionId: number) => HTMLVideoElement | null} getVideo
 * @param {(s: Session, barcode: BarcodeDetected) => void} onDetected
 */
export function syncBarcodeScan(s, getVideo, onDetected) {
  stopBarcodeScan(s);
  const scan = s.barcodeScan;
  if (!s.active || !scan || !scan.enabled) return;

  const Ctor = /** @type {{ BarcodeDetector?: WebBarcodeDetectorCtor }} */ (globalThis).BarcodeDetector;
  if (typeof Ctor !== 'function') return;

  /** @type {Set<number> | null} */
  let allowed = null;
  /** @type {string[] | undefined} */
  let requestedWebFormats;
  if (Array.isArray(scan.formats) && scan.formats.length > 0) {
    allowed = new Set(scan.formats);
    const mapped = scan.formats.map((f) => FORMAT_TO_WEB[f]).filter((f) => typeof f === 'string');
    if (mapped.length === 0) return;
    requestedWebFormats = mapped;
  }

  /** @type {WebBarcodeDetector} */
  let detector;
  try {
    detector = requestedWebFormats ? new Ctor({ formats: requestedWebFormats }) : new Ctor();
  } catch (_) {
    // Browser rejected one of the requested formats; fall back to default detector and filter locally.
    try {
      detector = new Ctor();
    } catch (_) {
      return;
    }
  }

  const throttleMs = scan.throttleMs > 0 ? scan.throttleMs : NvCameraBarcodePolicy.cameraDefaultBarcodeThrottleMs;
  const pollMs = Math.max(16, Math.min(throttleMs, 100));
  /** @type {ScanHandle} */
  const handle = { timer: null, inFlight: false, stopped: false, recent: new Map() };

  const schedule = () => {
    if (handle.stopped) return;
    handle.timer = setTimeout(tick, pollMs);
  };

  const tick = async () => {
    handle.timer = null;
    if (handle.stopped || !s.active) return;
    if (handle.inFlight) {
      schedule();
      return;
    }
    const video = getVideo(s.id);
    if (!video || video.readyState < 2 || video.videoWidth <= 0 || video.videoHeight <= 0) {
      schedule();
      return;
    }
    handle.inFlight = true;
    try {
      const results = await detector.detect(video);
      if (handle.stopped || !s.active) return;
      const now = performance.now();
      const vw = video.videoWidth;
      const vh = video.videoHeight;
      for (const item of results ?? []) {
        const fmt = item.format ? WEB_TO_FORMAT[item.format] : undefined;
        if (fmt === undefined) continue;
        if (allowed && !allowed.has(fmt)) continue;
        const value = truncateUtf8(String(item.rawValue ?? ''));
        if (!value) continue;
        const key = `${fmt}:${value}`;
        const prev = handle.recent.get(key);
        if (prev !== undefined && now - prev < throttleMs) continue;
        if (prev !== undefined) {
          handle.recent.delete(key);
        } else if (handle.recent.size >= MAX_THROTTLE_ENTRIES) {
          const oldest = handle.recent.keys().next().value;
          if (oldest !== undefined) handle.recent.delete(oldest);
        }
        handle.recent.set(key, now);
        const bb = item.boundingBox;
        const x = bb ? clamp(bb.x / vw, 0, 1) : 0;
        const y = bb ? clamp(bb.y / vh, 0, 1) : 0;
        const width = bb ? clamp(bb.width / vw, 0, 1 - x) : 0;
        const height = bb ? clamp(bb.height / vh, 0, 1 - y) : 0;
        onDetected(s, { sessionId: s.id, format: fmt, value, x, y, width, height });
      }
    } catch (_) {
      // Transient frame decode errors are ignored; scanning continues on the next tick.
    } finally {
      handle.inFlight = false;
      schedule();
    }
  };

  s.barcodeStop = () => {
    handle.stopped = true;
    if (handle.timer !== null) {
      clearTimeout(handle.timer);
      handle.timer = null;
    }
  };
  handle.timer = setTimeout(tick, 0);
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
