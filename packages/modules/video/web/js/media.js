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

/**
 * Exact UTF-8 byte length of a JS string without allocating a `Uint8Array`.
 * @param {string} s
 */
function utf8ByteLen(s) {
  let bytes = 0;
  for (let i = 0; i < s.length; i += 1) {
    const c = s.charCodeAt(i);
    if (c <= 0x7f) {
      bytes += 1;
    } else if (c <= 0x7ff) {
      bytes += 2;
    } else if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
      const next = s.charCodeAt(i + 1);
      if (next >= 0xdc00 && next <= 0xdfff) {
        bytes += 4;
        i += 1;
      } else {
        bytes += 3;
      }
    } else {
      bytes += 3;
    }
  }
  return bytes;
}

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
 * @returns {string | null}
 */
export function validateMediaUri(uri) {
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

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
