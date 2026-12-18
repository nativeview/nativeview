// @ts-check
/**
 * Browser implementation of the `Clipboard` hybrid module (`impl = "host"`), bound to Rust by the
 * generated `nativeview_clipboard::export_clipboard_web_host!` wasm-bindgen glue. Type-checked
 * against the generated `CreateClipboardHost` (`web_host_js_typecheck`, [INV:web-host-generated-bindings]).
 * Embedded-NUL and PNG validation also runs in JS so `ClipboardClient.fromHost` upholds the same
 * contract as Rust `ClipboardContract`.
 *
 * A shadow buffer mirrors the system clipboard: synchronous reads answer from it (browsers only
 * read the clipboard asynchronously, behind a permission), and DOM `copy` / `cut` / `paste`
 * capture listeners keep it current.
 */

import { NvClipboardPolicy } from './nv_clipboard_policy.generated.js';

/** @typedef {import('../ts/clipboard_hybrid.generated.js').ClipboardFormat} ClipboardFormat */
/** @typedef {import('../ts/clipboard_hybrid.generated.js').HybridClipboardHost} HybridClipboardHost */
/** @typedef {import('../ts/clipboard_hybrid.generated.js').RichClipboardPayload} RichClipboardPayload */
/** @typedef {import('@nativeview/host').HybridHostRuntime} HybridHostRuntime */

const FMT_PLAIN_TEXT = 1;
const FMT_HTML = 2;
const FMT_RTF = 3;
const FMT_PNG = 4;
const FMT_FILES = 5;

/**
 * Reject embedded NUL characters (matches Rust `ClipboardContract::validate_clipboard_text`).
 * @param {HybridHostRuntime} rt
 * @param {string | null | undefined} value
 * @param {string} label
 */
function assertNoNul(rt, value, label) {
  if (typeof value === 'string' && value.includes('\0')) {
    throw rt.fail(rt.InvalidArg, `${label} must not contain NUL bytes`);
  }
}

/**
 * Validate a rich clipboard payload (non-empty representation set, zero embedded NUL bytes).
 * @param {HybridHostRuntime} rt
 * @param {RichClipboardPayload} payload
 * @returns {RichClipboardPayload}
 */
function validateRichPayload(rt, payload) {
  const normalized = {
    plainText: payload.plainText ?? null,
    html: payload.html ?? null,
    rtf: payload.rtf ?? null,
  };
  if (normalized.plainText === null && normalized.html === null && normalized.rtf === null) {
    throw rt.fail(rt.InvalidArg, 'rich clipboard payload must set at least one representation');
  }
  assertNoNul(rt, normalized.plainText, 'clipboard plainText');
  assertNoNul(rt, normalized.html, 'clipboard html');
  assertNoNul(rt, normalized.rtf, 'clipboard rtf');
  return normalized;
}

/**
 * Verify 8-byte PNG signature and bounded size.
 * @param {Uint8Array} bytes
 * @returns {boolean}
 */
function hasPngSignature(bytes) {
  const sig = NvClipboardPolicy.clipboardPngSignature;
  if (bytes.byteLength < sig.length || bytes.byteLength > NvClipboardPolicy.clipboardMaxImagePngBytes) {
    return false;
  }
  for (let i = 0; i < sig.length; i += 1) {
    if (bytes[i] !== sig[i]) return false;
  }
  return true;
}

/**
 * Copy a byte slice into an ArrayBuffer-backed Uint8Array (valid BlobPart in strict TS).
 * @param {Uint8Array} src
 * @returns {Uint8Array<ArrayBuffer>}
 */
function copyBytes(src) {
  const out = new Uint8Array(new ArrayBuffer(src.byteLength));
  out.set(src);
  return out;
}

/** @implements {HybridClipboardHost} */
class WebClipboardHost {
  /** @param {HybridHostRuntime} rt */
  constructor(rt) {
    this.rt = rt;
    /** @type {RichClipboardPayload | null} */
    this.shadow = null;
    /** @type {Uint8Array<ArrayBuffer> | null} */
    this.shadowPng = null;
    /** @type {Array<string> | null} */
    this.shadowFiles = null;
    /** @param {Event} e */
    this.copyListener = (e) => this.onCopyOrCut(/** @type {ClipboardEvent} */ (e));
    /** @param {Event} e */
    this.pasteListener = (e) => this.onPaste(/** @type {ClipboardEvent} */ (e));
    if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
      window.addEventListener('copy', this.copyListener, true);
      window.addEventListener('cut', this.copyListener, true);
      window.addEventListener('paste', this.pasteListener, true);
    }
  }

  dispose() {
    if (typeof window !== 'undefined' && typeof window.removeEventListener === 'function') {
      window.removeEventListener('copy', this.copyListener, true);
      window.removeEventListener('cut', this.copyListener, true);
      window.removeEventListener('paste', this.pasteListener, true);
    }
  }

  /** @param {DataTransfer | null} dt */
  captureDataTransfer(dt) {
    if (!dt) return false;
    const plain = dt.getData('text/plain');
    const html = dt.getData('text/html');
    const rtf = dt.getData('text/rtf');
    const hasRich = Boolean(plain || html || rtf);
    const names = dt.files && dt.files.length > 0
      ? Array.from(dt.files)
          .map((f) => f.name)
          .filter((n) => n.length > 0)
          .slice(0, NvClipboardPolicy.clipboardMaxFileListCount)
      : [];
    const hasFiles = names.length > 0;
    if (!hasRich && !hasFiles) return false;
    this.shadow = hasRich
      ? {
          plainText: plain || null,
          html: html || null,
          rtf: rtf || null,
        }
      : null;
    this.shadowFiles = hasFiles ? names : null;
    this.shadowPng = null;
    return true;
  }

  /** @param {ClipboardEvent} e */
  onCopyOrCut(e) {
    try {
      if (this.captureDataTransfer(e.clipboardData)) return;
      const el = typeof document !== 'undefined' ? document.activeElement : null;
      if (el !== null && 'value' in el && typeof el.value === 'string' && 'selectionStart' in el && 'selectionEnd' in el) {
        const start = Number(el.selectionStart ?? 0);
        const end = Number(el.selectionEnd ?? 0);
        if (end > start) {
          this.shadow = { plainText: el.value.slice(start, end), html: null, rtf: null };
          this.shadowPng = null;
          this.shadowFiles = null;
          return;
        }
      }
      const sel = typeof window.getSelection === 'function' ? String(window.getSelection() ?? '') : '';
      if (sel) {
        this.shadow = { plainText: sel, html: null, rtf: null };
        this.shadowPng = null;
        this.shadowFiles = null;
      }
    } catch {
      // A listener must never throw into the page's copy / cut dispatch.
    }
  }

  /** @param {ClipboardEvent} e */
  onPaste(e) {
    try {
      this.captureDataTransfer(e.clipboardData);
    } catch {
      // A listener must never throw into the page's paste dispatch.
    }
  }

  /** @returns {Clipboard | null} */
  api() {
    return typeof navigator !== 'undefined' && navigator.clipboard ? navigator.clipboard : null;
  }

  readText() {
    return this.shadow ? this.shadow.plainText : null;
  }

  /** @param {string} text */
  writeText(text) {
    assertNoNul(this.rt, text, 'clipboard text');
    this.shadow = { plainText: text, html: null, rtf: null };
    this.shadowPng = null;
    this.shadowFiles = null;
    this.api()?.writeText(text).catch(() => {});
  }

  hasText() {
    return this.shadow !== null && this.shadow.plainText !== null && this.shadow.plainText.length > 0;
  }

  clear() {
    this.shadow = null;
    this.shadowPng = null;
    this.shadowFiles = null;
    this.api()?.writeText('').catch(() => {});
  }

  /** @param {number} _requestId */
  async readTextAsync(_requestId) {
    const api = this.api();
    if (api === null || typeof api.readText !== 'function') return this.readText();
    try {
      const text = String((await api.readText()) ?? '');
      this.shadow = {
        plainText: text,
        html: this.shadow ? this.shadow.html : null,
        rtf: this.shadow ? this.shadow.rtf : null,
      };
      return text;
    } catch (err) {
      const e = this.rt.fromDomError(err, this.rt.Unsupported);
      if (e.code === this.rt.PermissionDenied || this.readText() === null) throw e;
      return this.readText();
    }
  }

  /**
   * @param {string} text
   * @param {number} _requestId
   */
  async writeTextAsync(text, _requestId) {
    assertNoNul(this.rt, text, 'clipboard text');
    const api = this.api();
    if (api === null || typeof api.writeText !== 'function') {
      this.shadow = { plainText: text, html: null, rtf: null };
      this.shadowPng = null;
      this.shadowFiles = null;
      return;
    }
    try {
      await api.writeText(text);
      this.shadow = { plainText: text, html: null, rtf: null };
      this.shadowPng = null;
      this.shadowFiles = null;
    } catch (err) {
      throw this.rt.fromDomError(err, this.rt.IoError);
    }
  }

  readRich() {
    return this.shadow ? { ...this.shadow } : null;
  }

  /** @param {RichClipboardPayload} payload */
  writeRich(payload) {
    const normalized = validateRichPayload(this.rt, payload);
    this.shadow = normalized;
    this.shadowPng = null;
    this.shadowFiles = null;
    void this.writeRichToApi(this.shadow).catch(() => {});
  }

  /** @param {ClipboardFormat} format */
  hasFormat(format) {
    if (format === FMT_PNG) {
      return this.shadowPng !== null && this.shadowPng.byteLength >= NvClipboardPolicy.clipboardPngSignature.length;
    }
    if (format === FMT_FILES) {
      return this.shadowFiles !== null && this.shadowFiles.length > 0;
    }
    if (this.shadow === null) return false;
    if (format === FMT_PLAIN_TEXT) {
      return this.shadow.plainText !== null && this.shadow.plainText.length > 0;
    }
    if (format === FMT_HTML) {
      return this.shadow.html !== null && this.shadow.html.length > 0;
    }
    if (format === FMT_RTF) {
      return this.shadow.rtf !== null && this.shadow.rtf.length > 0;
    }
    return false;
  }

  /** @param {RichClipboardPayload} payload */
  async writeRichToApi(payload) {
    const api = this.api();
    if (api === null) return;
    const canRich = typeof api.write === 'function' && typeof ClipboardItem === 'function' && typeof Blob === 'function';
    if (canRich) {
      /** @type {Record<string, Blob>} */
      const items = {};
      if (payload.plainText !== null) {
        items['text/plain'] = new Blob([payload.plainText], { type: 'text/plain' });
      }
      if (payload.html !== null) {
        items['text/html'] = new Blob([payload.html], { type: 'text/html' });
      }
      if (Object.keys(items).length > 0) {
        try {
          await api.write([new ClipboardItem(items)]);
          return;
        } catch (err) {
          if (payload.plainText === null || typeof api.writeText !== 'function') throw err;
        }
      }
    }
    if (payload.plainText !== null && typeof api.writeText === 'function') {
      await api.writeText(payload.plainText);
    }
  }

  /** @param {number} _requestId */
  async readRichAsync(_requestId) {
    const api = this.api();
    if (api !== null && typeof api.read === 'function') {
      try {
        const items = await api.read();
        const item = items[0];
        if (!item) return this.readRich();
        /** @type {string | null} */
        let plainText = null;
        /** @type {string | null} */
        let html = null;
        /** @type {string | null} */
        let rtf = null;
        if (item.types.includes('text/plain')) {
          plainText = await (await item.getType('text/plain')).text();
        }
        if (item.types.includes('text/html')) {
          html = await (await item.getType('text/html')).text();
        }
        if (item.types.includes('text/rtf')) {
          rtf = await (await item.getType('text/rtf')).text();
        }
        if (plainText === null && html === null && rtf === null) return null;
        this.shadow = { plainText, html, rtf };
        return { ...this.shadow };
      } catch (err) {
        const e = this.rt.fromDomError(err, this.rt.Unsupported);
        if (e.code === this.rt.PermissionDenied) throw e;
        if (this.shadow !== null) return { ...this.shadow };
      }
    }
    const text = await this.readTextAsync(_requestId);
    if (text === null) return null;
    return {
      plainText: text,
      html: this.shadow ? this.shadow.html : null,
      rtf: this.shadow ? this.shadow.rtf : null,
    };
  }

  /**
   * @param {RichClipboardPayload} payload
   * @param {number} _requestId
   */
  async writeRichAsync(payload, _requestId) {
    const normalized = validateRichPayload(this.rt, payload);
    const api = this.api();
    if (api === null) {
      this.shadow = normalized;
      this.shadowPng = null;
      this.shadowFiles = null;
      return;
    }
    try {
      await this.writeRichToApi(normalized);
      this.shadow = normalized;
      this.shadowPng = null;
      this.shadowFiles = null;
    } catch (err) {
      throw this.rt.fromDomError(err, this.rt.IoError);
    }
  }

  readImagePng() {
    return this.shadowPng !== null ? copyBytes(this.shadowPng) : null;
  }

  /** @param {Uint8Array} png */
  writeImagePng(png) {
    if (!hasPngSignature(png)) {
      throw this.rt.fail(this.rt.InvalidArg, 'clipboard image/png bytes must carry a valid PNG signature within size bounds');
    }
    const copy = copyBytes(png);
    this.shadow = null;
    this.shadowFiles = null;
    this.shadowPng = copy;
    const api = this.api();
    if (api !== null && typeof api.write === 'function' && typeof ClipboardItem === 'function' && typeof Blob === 'function') {
      const blob = new Blob([copy], { type: 'image/png' });
      void api.write([new ClipboardItem({ 'image/png': blob })]).catch(() => {});
    }
  }

  /** @param {number} _requestId */
  async readImagePngAsync(_requestId) {
    const api = this.api();
    if (api !== null && typeof api.read === 'function') {
      try {
        const items = await api.read();
        for (const item of items) {
          if (item.types.includes('image/png')) {
            const blob = await item.getType('image/png');
            if (
              blob.size < NvClipboardPolicy.clipboardPngSignature.length ||
              blob.size > NvClipboardPolicy.clipboardMaxImagePngBytes
            ) {
              throw this.rt.fail(this.rt.Codec, 'clipboard image/png blob size is out of bounds');
            }
            const bytes = new Uint8Array(await blob.arrayBuffer());
            if (!hasPngSignature(bytes)) {
              throw this.rt.fail(this.rt.Codec, 'clipboard image/png content does not have a valid PNG signature');
            }
            this.shadowPng = bytes;
            return copyBytes(bytes);
          }
        }
        this.shadowPng = null;
        return null;
      } catch (err) {
        const e = this.rt.fromDomError(err, this.rt.Unsupported);
        if (e.code === this.rt.PermissionDenied || e.code === this.rt.Codec) throw e;
        if (this.shadowPng !== null) return copyBytes(this.shadowPng);
        throw e;
      }
    }
    return this.readImagePng();
  }

  /**
   * @param {Uint8Array} png
   * @param {number} _requestId
   */
  async writeImagePngAsync(png, _requestId) {
    if (!hasPngSignature(png)) {
      throw this.rt.fail(this.rt.InvalidArg, 'clipboard image/png bytes must carry a valid PNG signature within size bounds');
    }
    const copy = copyBytes(png);
    const api = this.api();
    if (api === null || typeof api.write !== 'function' || typeof ClipboardItem !== 'function' || typeof Blob !== 'function') {
      this.shadow = null;
      this.shadowFiles = null;
      this.shadowPng = copy;
      return;
    }
    try {
      const blob = new Blob([copy], { type: 'image/png' });
      await api.write([new ClipboardItem({ 'image/png': blob })]);
      this.shadow = null;
      this.shadowFiles = null;
      this.shadowPng = copy;
    } catch (err) {
      throw this.rt.fromDomError(err, this.rt.IoError);
    }
  }

  readFiles() {
    return this.shadowFiles !== null ? [...this.shadowFiles] : null;
  }

  /** @param {Array<string>} _paths */
  writeFiles(_paths) {
    throw this.rt.fail(this.rt.Unsupported, 'browser Clipboard API cannot write OS file lists');
  }

  /** @param {number} _requestId */
  async readFilesAsync(_requestId) {
    return this.readFiles();
  }

  /**
   * @param {Array<string>} _paths
   * @param {number} _requestId
   */
  async writeFilesAsync(_paths, _requestId) {
    throw this.rt.fail(this.rt.Unsupported, 'browser Clipboard API cannot write OS file lists');
  }
}

/** @type {import('../ts/clipboard_hybrid.generated.js').CreateClipboardHost} */
export const createClipboardHost = (_events, rt) => new WebClipboardHost(rt);
