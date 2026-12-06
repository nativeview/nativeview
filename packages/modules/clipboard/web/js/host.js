// @ts-check
/**
 * Browser implementation of the `Clipboard` hybrid module (`impl = "host"`), bound to Rust by the
 * generated `nativeview_clipboard::export_clipboard_web_host!` wasm-bindgen glue. Type-checked
 * against the generated `HybridClipboardHost` (`web_host_js_typecheck`, [INV:web-host-generated-bindings]).
 *
 * A shadow buffer mirrors the system clipboard: synchronous reads answer from it (browsers only
 * read the clipboard asynchronously, behind a permission), and DOM `copy` / `cut` / `paste`
 * capture listeners keep it current.
 */

/** @typedef {import('../ts/clipboard_hybrid.generated.ts').HybridClipboardHost} HybridClipboardHost */
/** @typedef {typeof import('@nativeview/host').ModStatus} ModStatusTable */

/**
 * @param {number} code
 * @param {string} message
 */
function fail(code, message) {
  return Object.assign(new Error(message), { code });
}

/** @param {unknown} err */
function errorName(err) {
  return err !== null && typeof err === 'object' && 'name' in err ? String(err.name) : '';
}

/** @implements {HybridClipboardHost} */
class WebClipboardHost {
  /** @param {ModStatusTable} status */
  constructor(status) {
    this.status = status;
    /** @type {string | null} */
    this.shadow = null;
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

  /** @param {ClipboardEvent} e */
  onCopyOrCut(e) {
    const data = e.clipboardData ? e.clipboardData.getData('text/plain') : '';
    if (data) {
      this.shadow = data;
      return;
    }
    const el = typeof document !== 'undefined' ? document.activeElement : null;
    if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
      const start = el.selectionStart ?? 0;
      const end = el.selectionEnd ?? 0;
      if (end > start) {
        this.shadow = el.value.slice(start, end);
        return;
      }
    }
    const sel = typeof window.getSelection === 'function' ? String(window.getSelection() ?? '') : '';
    if (sel) this.shadow = sel;
  }

  /** @param {ClipboardEvent} e */
  onPaste(e) {
    const data = e.clipboardData ? e.clipboardData.getData('text/plain') : '';
    if (data) this.shadow = data;
  }

  /** @param {string} text */
  validate(text) {
    if (text.includes('\0')) throw fail(this.status.InvalidArg, 'clipboard text must not contain NUL bytes');
  }

  /** @returns {Clipboard | null} */
  api() {
    return typeof navigator !== 'undefined' && navigator.clipboard ? navigator.clipboard : null;
  }

  /** @param {unknown} err */
  writeError(err) {
    const name = errorName(err);
    return name === 'NotAllowedError' || name === 'SecurityError'
      ? fail(this.status.PermissionDenied, name)
      : fail(this.status.IoError, name || 'clipboard write failed');
  }

  readText() {
    return this.shadow;
  }

  /** @param {string} text */
  writeText(text) {
    this.validate(text);
    this.shadow = text;
    this.api()?.writeText(text).catch(() => {});
  }

  hasText() {
    return this.shadow !== null && this.shadow.length > 0;
  }

  clear() {
    this.shadow = null;
    this.api()?.writeText('').catch(() => {});
  }

  /** @param {number} _requestId */
  async readTextAsync(_requestId) {
    const api = this.api();
    if (api === null || typeof api.readText !== 'function') return this.shadow;
    try {
      const text = String(await api.readText());
      this.shadow = text;
      return text;
    } catch (err) {
      const name = errorName(err);
      if (name === 'NotAllowedError' || name === 'SecurityError') throw fail(this.status.PermissionDenied, name);
      if (this.shadow !== null) return this.shadow;
      throw fail(this.status.Unsupported, name || 'clipboard read failed');
    }
  }

  /**
   * @param {string} text
   * @param {number} _requestId
   */
  async writeTextAsync(text, _requestId) {
    this.validate(text);
    const api = this.api();
    if (api === null || typeof api.writeText !== 'function') {
      this.shadow = text;
      return;
    }
    try {
      await api.writeText(text);
      this.shadow = text;
    } catch (err) {
      throw this.writeError(err);
    }
  }
}

/** @type {import('../ts/clipboard_hybrid.generated.ts').CreateClipboardHost} */
export const createClipboardHost = (_events, status) => new WebClipboardHost(status);
