// @ts-check
/**
 * Browser implementation of the `Share` hybrid module (`impl = "host"`), bound to Rust by
 * `nativeview_share::export_share_web_host!` and type-checked against the generated
 * `ShareProvider` (`web_host_js_typecheck`, [INV:web-host-generated-bindings]).
 */

import { NvSharePolicy } from './nv_share_policy.generated.js';

/** @typedef {import('../ts/share_hybrid.generated.js').ShareProvider} ShareProvider */
/** @typedef {import('../ts/share_hybrid.generated.js').ShareOutcome} ShareOutcome */
/** @typedef {import('../ts/share_hybrid.generated.js').SharePayload} SharePayload */
/** @typedef {import('../ts/share_hybrid.generated.js').ShareResult} ShareResult */
/** @typedef {import('@nativeview/host').HybridHostRuntime} HybridHostRuntime */

const OUTCOME_COMPLETED = /** @type {ShareOutcome} */ (1);
const OUTCOME_DISMISSED = /** @type {ShareOutcome} */ (2);

const UTF8_ENCODER = new TextEncoder();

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
  if (!url || UTF8_ENCODER.encode(url).byteLength > NvSharePolicy.maxShareUrlBytes) return false;
  if (hasDisallowedControls(url, false)) return false;
  if (/\s/.test(url)) return false;
  const lower = url.toLowerCase();
  for (const scheme of ['https://', 'http://']) {
    if (lower.startsWith(scheme)) {
      const authorityStart = url.charAt(scheme.length);
      return authorityStart !== '' && !'/?#'.includes(authorityStart);
    }
  }
  if (lower.startsWith('mailto:')) return url.length > 'mailto:'.length;
  return false;
}

/** @returns {Navigator | null} */
function getNavigator() {
  if (typeof globalThis === 'undefined') return null;
  const nav = /** @type {{ navigator?: Navigator }} */ (globalThis).navigator;
  return nav && typeof nav === 'object' ? nav : null;
}

/** @implements {ShareProvider} */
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
        UTF8_ENCODER.encode(payload.title).byteLength > this.maxTitleBytes ||
        hasDisallowedControls(payload.title, false)
      ) {
        throw this.rt.fail(this.rt.InvalidArg, 'Invalid share title');
      }
    }
    if (payload.subject !== null && payload.subject !== undefined) {
      if (
        UTF8_ENCODER.encode(payload.subject).byteLength > this.maxSubjectBytes ||
        hasDisallowedControls(payload.subject, false)
      ) {
        throw this.rt.fail(this.rt.InvalidArg, 'Invalid share subject');
      }
    }

    let hasText = false;
    if (payload.text !== null && payload.text !== undefined) {
      if (
        UTF8_ENCODER.encode(payload.text).byteLength > this.maxTextBytes ||
        hasDisallowedControls(payload.text, true)
      ) {
        throw this.rt.fail(this.rt.InvalidArg, 'Invalid share text');
      }
      hasText = payload.text.trim().length > 0;
    }

    let hasUrl = false;
    if (payload.url !== null && payload.url !== undefined) {
      if (UTF8_ENCODER.encode(payload.url).byteLength > this.maxUrlBytes || !isAllowedShareUrl(payload.url)) {
        throw this.rt.fail(this.rt.InvalidArg, 'Invalid or disallowed share URL');
      }
      hasUrl = true;
    }

    const filePaths = Array.isArray(payload.filePaths) ? payload.filePaths : [];
    if (filePaths.length + (payload.attachment ? 1 : 0) > this.maxFilePaths) {
      throw this.rt.fail(this.rt.InvalidArg, 'Too many share file paths');
    }
    for (const fp of filePaths) {
      if (
        !fp ||
        fp.trim().length === 0 ||
        UTF8_ENCODER.encode(fp).byteLength > this.maxFilePathBytes ||
        hasDisallowedControls(fp, false)
      ) {
        throw this.rt.fail(this.rt.InvalidArg, 'Invalid share file path');
      }
    }

    const hasFiles = filePaths.length > 0;
    const file = payload.attachment;
    if (file != null && (
      !(file.data instanceof Uint8Array) || typeof file.name !== 'string' ||
      !file.name.trim() || UTF8_ENCODER.encode(file.name).byteLength > NvSharePolicy.maxShareFileNameBytes || hasDisallowedControls(file.name, false) ||
      /[<>:"/\\|?*]|[. ]$|^(con|prn|aux|nul|(com|lpt)[0-9\u00b9\u00b2\u00b3])( *\.|$)/i.test(file.name) ||
      typeof file.mimeType !== 'string' || !/^[a-z0-9!#$&^_.+-]{1,127}\/[a-z0-9!#$&^_.+-]{1,127}$/i.test(file.mimeType)
    )) throw this.rt.fail(this.rt.InvalidArg, 'Invalid share attachment');
    if (!hasText && !hasUrl && !hasFiles && !file) {
      throw this.rt.fail(this.rt.InvalidArg, 'Share payload must include text, url, filePaths, or an attachment');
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
    if (file) {
      if (typeof File !== 'function' || typeof nav.canShare !== 'function') {
        throw this.rt.fail(this.rt.Unsupported, 'File sharing is unavailable');
      }
      shareData.files = [new File([/** @type {BlobPart} */ (file.data)], file.name, { type: file.mimeType })];
    }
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
        activityType: UTF8_ENCODER.encode(activity).byteLength <= this.maxActivityTypeBytes ? activity : null,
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
