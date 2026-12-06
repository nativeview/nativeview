// @ts-check
/**
 * Browser implementation of the `Clipboard` hybrid module (`impl = "host"`), bound to Rust by the
 * generated `nativeview_clipboard::export_clipboard_web_host!` wasm-bindgen glue. Type-checked
 * against the generated `CreateClipboardHost` (`web_host_js_typecheck`, [INV:web-host-generated-bindings]).
 * Argument validation (NUL bytes) runs in Rust (`ClipboardContract`) before every call.
 *
 * A shadow buffer mirrors the system clipboard: synchronous reads answer from it (browsers only
 * read the clipboard asynchronously, behind a permission), and DOM `copy` / `cut` / `paste`
 * capture listeners keep it current.
 */

/** @typedef {import('../ts/clipboard_hybrid.generated.js').HybridClipboardHost} HybridClipboardHost */
/** @typedef {import('@nativeview/host').HybridHostRuntime} HybridHostRuntime */

/** @implements {HybridClipboardHost} */
class WebClipboardHost {
  /** @param {HybridHostRuntime} rt */
  constructor(rt) {
    this.rt = rt;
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
    try {
      const data = e.clipboardData ? e.clipboardData.getData('text/plain') : '';
      if (data) {
        this.shadow = data;
        return;
      }
      const el = typeof document !== 'undefined' ? document.activeElement : null;
      if (el !== null && 'value' in el && typeof el.value === 'string' && 'selectionStart' in el && 'selectionEnd' in el) {
        const start = Number(el.selectionStart ?? 0);
        const end = Number(el.selectionEnd ?? 0);
        if (end > start) {
          this.shadow = el.value.slice(start, end);
          return;
        }
      }
      const sel = typeof window.getSelection === 'function' ? String(window.getSelection() ?? '') : '';
      if (sel) this.shadow = sel;
    } catch {
      // A listener must never throw into the page's copy / cut dispatch.
    }
  }

  /** @param {ClipboardEvent} e */
  onPaste(e) {
    try {
      const data = e.clipboardData ? e.clipboardData.getData('text/plain') : '';
      if (data) this.shadow = data;
    } catch {
      // A listener must never throw into the page's paste dispatch.
    }
  }

  /** @returns {Clipboard | null} */
  api() {
    return typeof navigator !== 'undefined' && navigator.clipboard ? navigator.clipboard : null;
  }

  readText() {
    return this.shadow;
  }

  /** @param {string} text */
  writeText(text) {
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
      const text = String((await api.readText()) ?? '');
      this.shadow = text;
      return text;
    } catch (err) {
      const e = this.rt.fromDomError(err, this.rt.Unsupported);
      if (e.code === this.rt.PermissionDenied || this.shadow === null) throw e;
      return this.shadow;
    }
  }

  /**
   * @param {string} text
   * @param {number} _requestId
   */
  async writeTextAsync(text, _requestId) {
    const api = this.api();
    if (api === null || typeof api.writeText !== 'function') {
      this.shadow = text;
      return;
    }
    try {
      await api.writeText(text);
      this.shadow = text;
    } catch (err) {
      throw this.rt.fromDomError(err, this.rt.IoError);
    }
  }
}

/** @type {import('../ts/clipboard_hybrid.generated.js').CreateClipboardHost} */
export const createClipboardHost = (_events, rt) => new WebClipboardHost(rt);
