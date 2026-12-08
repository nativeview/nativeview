// @ts-check
/**
 * Browser implementation of the `Share` hybrid module (`impl = "host"`), bound to Rust by
 * `nativeview_share::export_share_web_host!` and type-checked against the generated
 * `HybridShareHost` (`web_host_js_typecheck`, [INV:web-host-generated-bindings]).
 */

import { NvSharePolicy } from './nv_share_policy.generated.js';

/** @typedef {import('../ts/share_hybrid.generated.js').HybridShareHost} HybridShareHost */
/** @typedef {import('../ts/share_hybrid.generated.js').ShareOutcome} ShareOutcome */
/** @typedef {import('../ts/share_hybrid.generated.js').SharePayload} SharePayload */
/** @typedef {import('../ts/share_hybrid.generated.js').ShareResult} ShareResult */
/** @typedef {import('@nativeview/host').HybridHostRuntime} HybridHostRuntime */

const OUTCOME_COMPLETED = /** @type {ShareOutcome} */ (1);
const OUTCOME_DISMISSED = /** @type {ShareOutcome} */ (2);

const UTF8_ENCODER = typeof TextEncoder !== 'undefined' ? new TextEncoder() : null;

/**
 * Returns the UTF-8 byte length of `str`.
 * @param {string} str
 * @returns {number}
 */
function utf8ByteLength(str) {
  if (UTF8_ENCODER) return UTF8_ENCODER.encode(str).byteLength;
  let bytes = 0;
  for (let i = 0; i < str.length; i += 1) {
    const code = str.charCodeAt(i);
    if (code < 0x80) bytes += 1;
    else if (code < 0x800) bytes += 2;
    else if (code >= 0xd800 && code <= 0xdbff) {
      bytes += 4;
      i += 1;
    } else bytes += 3;
  }
  return bytes;
}

/**
 * @param {string} str
 * @param {boolean} allowMultiline
 * @returns {boolean}
 */
function hasDisallowedControls(str, allowMultiline) {
  for (let i = 0; i < str.length; i += 1) {
    const code = str.charCodeAt(i);
    if (code === 0 || code === 0x7f) return true;
    if (code < 0x20) {
      if (!allowMultiline || (code !== 0x0a && code !== 0x0d && code !== 0x09)) return true;
    }
    if (
      (code >= 0x80 && code <= 0x9f) ||
      code === 0x061c ||
      (code >= 0x200e && code <= 0x200f) ||
      (code >= 0x2028 && code <= 0x202e) ||
      (code >= 0x2066 && code <= 0x2069)
    ) {
      return true;
    }
  }
  return false;
}

/**
 * @param {string} url
 * @returns {boolean}
 */
function isAllowedShareUrl(url) {
  if (!url || utf8ByteLength(url) > NvSharePolicy.maxShareUrlBytes) return false;
  if (hasDisallowedControls(url, false)) return false;
  for (let i = 0; i < url.length; i += 1) {
    if (/\s/.test(url[i])) return false;
  }
  const lower = url.toLowerCase();
  if (lower.startsWith('https://')) {
    return url.length > 8 && !'/?#'.includes(url[8]);
  }
  if (lower.startsWith('http://')) {
    return url.length > 7 && !'/?#'.includes(url[7]);
  }
  if (lower.startsWith('mailto:')) return url.length > 7;
  return false;
}

/** @returns {Navigator | null} */
function getNavigator() {
  if (typeof globalThis === 'undefined') return null;
  const nav = /** @type {{ navigator?: Navigator }} */ (globalThis).navigator;
  return nav && typeof nav === 'object' ? nav : null;
}

/** @implements {HybridShareHost} */
class WebShareHost {
  /**
   * @param {unknown} _events
   * @param {HybridHostRuntime} rt
   */
  constructor(_events, rt) {
    this.rt = rt;
    this.maxTitleBytes = NvSharePolicy.maxShareTitleBytes;
    this.maxSubjectBytes = NvSharePolicy.maxShareSubjectBytes;
    this.maxTextBytes = NvSharePolicy.maxShareTextBytes;
    this.maxUrlBytes = NvSharePolicy.maxShareUrlBytes;
    this.maxFilePaths = NvSharePolicy.maxShareFilePaths;
    this.maxFilePathBytes = NvSharePolicy.maxShareFilePathBytes;
    this.maxActivityTypeBytes = NvSharePolicy.maxShareActivityTypeBytes;
  }

  /** @returns {boolean} */
  canShare() {
    const nav = getNavigator();
    if (!nav || typeof nav.share !== 'function') return false;
    if (typeof nav.canShare === 'function') {
      try {
        return Boolean(nav.canShare({ text: 'ok' }));
      } catch {
        return false;
      }
    }
    return true;
  }

  /**
   * @param {SharePayload} payload
   * @returns {Promise<ShareResult>}
   */
  async share(payload) {
    if (!payload || typeof payload !== 'object') {
      throw this.rt.fail(this.rt.InvalidArg, 'Share payload is required');
    }

    if (payload.title !== null && payload.title !== undefined) {
      if (
        utf8ByteLength(payload.title) > this.maxTitleBytes ||
        hasDisallowedControls(payload.title, false)
      ) {
        throw this.rt.fail(this.rt.InvalidArg, 'Invalid share title');
      }
    }
    if (payload.subject !== null && payload.subject !== undefined) {
      if (
        utf8ByteLength(payload.subject) > this.maxSubjectBytes ||
        hasDisallowedControls(payload.subject, false)
      ) {
        throw this.rt.fail(this.rt.InvalidArg, 'Invalid share subject');
      }
    }

    let hasText = false;
    if (payload.text !== null && payload.text !== undefined) {
      if (
        utf8ByteLength(payload.text) > this.maxTextBytes ||
        hasDisallowedControls(payload.text, true)
      ) {
        throw this.rt.fail(this.rt.InvalidArg, 'Invalid share text');
      }
      hasText = payload.text.trim().length > 0;
    }

    let hasUrl = false;
    if (payload.url !== null && payload.url !== undefined) {
      if (utf8ByteLength(payload.url) > this.maxUrlBytes || !isAllowedShareUrl(payload.url)) {
        throw this.rt.fail(this.rt.InvalidArg, 'Invalid or disallowed share URL');
      }
      hasUrl = true;
    }

    const filePaths = Array.isArray(payload.filePaths) ? payload.filePaths : [];
    if (filePaths.length > this.maxFilePaths) {
      throw this.rt.fail(this.rt.InvalidArg, 'Too many share file paths');
    }
    for (const fp of filePaths) {
      if (
        !fp ||
        fp.trim().length === 0 ||
        utf8ByteLength(fp) > this.maxFilePathBytes ||
        hasDisallowedControls(fp, false)
      ) {
        throw this.rt.fail(this.rt.InvalidArg, 'Invalid share file path');
      }
    }

    const hasFiles = filePaths.length > 0;
    if (!hasText && !hasUrl && !hasFiles) {
      throw this.rt.fail(this.rt.InvalidArg, 'Share payload must include text, url, or filePaths');
    }

    if (hasFiles) {
      throw this.rt.fail(
        this.rt.Unsupported,
        'Web Share API cannot share arbitrary local file paths',
      );
    }

    const nav = getNavigator();
    if (!nav || typeof nav.share !== 'function') {
      throw this.rt.fail(this.rt.Unsupported, 'Web Share API is unavailable');
    }

    /** @type {ShareData} */
    const shareData = {};
    const effectiveTitle =
      payload.title && payload.title.length > 0
        ? payload.title
        : payload.subject && payload.subject.length > 0
          ? payload.subject
          : undefined;
    if (effectiveTitle !== undefined) {
      shareData.title = effectiveTitle;
    }
    if (hasText && payload.text !== null && payload.text !== undefined) {
      shareData.text = payload.text;
    }
    if (hasUrl && payload.url !== null && payload.url !== undefined) {
      shareData.url = payload.url;
    }

    if (typeof nav.canShare === 'function') {
      let supported = false;
      try {
        supported = Boolean(nav.canShare(shareData));
      } catch {
        supported = false;
      }
      if (!supported) {
        throw this.rt.fail(this.rt.Unsupported, 'Share payload is unsupported by navigator.canShare');
      }
    }

    try {
      await nav.share(shareData);
      const activity = 'web.share';
      return {
        outcome: OUTCOME_COMPLETED,
        activityType: utf8ByteLength(activity) <= this.maxActivityTypeBytes ? activity : null,
      };
    } catch (err) {
      const name = err && typeof err === 'object' && 'name' in err ? String(err.name) : '';
      if (name === 'AbortError') {
        return { outcome: OUTCOME_DISMISSED, activityType: null };
      }
      if (name === 'NotAllowedError') {
        throw this.rt.fail(this.rt.PermissionDenied, 'Web Share requires a transient user gesture');
      }
      if (name === 'DataError') {
        throw this.rt.fail(this.rt.Unsupported, 'Web Share payload is unsupported by browser');
      }
      if (name === 'TypeError') {
        throw this.rt.fail(this.rt.InvalidArg, 'Invalid Web Share payload');
      }
      throw this.rt.fromDomError(err, this.rt.IoError);
    }
  }
}

/** @type {import('../ts/share_hybrid.generated.js').CreateShareHost} */
export const createShareHost = (events, rt) => new WebShareHost(events, rt);
