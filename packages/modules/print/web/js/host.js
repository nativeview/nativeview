// @ts-check
/** @typedef {import('../ts/print_hybrid.generated.js').PrintOptions} PrintOptions */
/** @typedef {import('../ts/print_hybrid.generated.js').PrintResult} PrintResult */

const PAPER_SIZES = /** @type {const} */ ([
  ['A4', 595.28, 841.89], ['letter', 612, 792], ['legal', 612, 1008], ['A5', 419.53, 595.28],
]);
const STYLE_ATTR = 'data-nv-print-page';
const MAX_PDF_BYTES = 64 * 1024 * 1024;
const MAX_HTML_BYTES = 16 * 1024 * 1024;
const PRINT_CSP = `<meta http-equiv="Content-Security-Policy" content="default-src 'self' data: blob: https:; style-src 'unsafe-inline' 'self' https:; script-src 'none'; object-src 'none'">`;

/** @param {string} ranges */
function validateRanges(ranges) {
  if (!ranges.trim()) return;
  for (const token of ranges.split(',')) {
    const match = /^\s*(\d+)(?:\s*-\s*(\d+))?\s*$/.exec(token);
    const start = Number(match?.[1]);
    const end = Number(match?.[2] ?? start);
    if (!(start >= 1 && end >= start && end <= 0xFFFFFFFF)) throw new TypeError('Invalid page range');
  }
}

/** @param {PrintOptions} opts */
function buildPageCss(opts) {
  if (!Number.isInteger(opts?.copies) || opts.copies < 1 || opts.copies > 999) throw new TypeError('Invalid copies');
  validateRanges(opts.pageRanges);
  const m = opts.margins;
  const ms = [m.topPt, m.rightPt, m.bottomPt, m.leftPt];
  if (!ms.every(v => Number.isFinite(v) && v >= 0 && v <= 6480)) throw new TypeError('Invalid margins');
  const landscape = opts.orientation === 1;
  const preset = opts.paperSize === 4 ? undefined : PAPER_SIZES[opts.paperSize];
  const w = preset?.[1] ?? opts.customWidthPt;
  const h = preset?.[2] ?? opts.customHeightPt;
  if ((!preset && opts.paperSize !== 4) || !Number.isFinite(w) || !Number.isFinite(h) ||
      w < 72 || h < 72 || w > 14400 || h > 14400) throw new TypeError('Invalid paper size');
  const [width, height] = landscape ? [h, w] : [w, h];
  if (m.leftPt + m.rightPt >= width || m.topPt + m.bottomPt >= height) throw new TypeError('Empty printable area');
  const size = preset ? `${preset[0]} ${landscape ? 'landscape' : 'portrait'}` : `${width}pt ${height}pt`;
  const adjust = opts.printBackgrounds ? 'exact' : 'economy';
  return `@page { size: ${size}; margin: ${ms.map(v => v + 'pt').join(' ')}; }\n` +
    `@media print { html, body { -webkit-print-color-adjust: ${adjust}; print-color-adjust: ${adjust}; } }`;
}

/** @param {Uint8Array} bytes */
function isValidPdf(bytes) {
  return bytes && bytes.byteLength >= 9 && bytes.byteLength <= MAX_PDF_BYTES &&
    bytes[0] === 0x25 && bytes[1] === 0x50 && bytes[2] === 0x44 && bytes[3] === 0x46 && bytes[4] === 0x2D &&
    bytes[5] >= 48 && bytes[5] <= 57 && bytes[6] === 46 && bytes[7] >= 48 && bytes[7] <= 57 &&
    (bytes[8] === 10 || bytes[8] === 13);
}

/** @param {string} html */
function htmlByteLength(html) {
  return typeof TextEncoder === 'function' ? new TextEncoder().encode(html).byteLength : html.length * 2;
}

function isMobileBrowser() {
  const ua = globalThis.navigator?.userAgent ?? '';
  return /Android|iPhone|iPad|iPod|Mobile/i.test(ua);
}

/** @param {string} html @param {string} css */
function prepareSafePrintHtml(html, css) {
  const headInsert = `${PRINT_CSP}<style ${STYLE_ATTR}="1">${css}</style>`;
  const match = /^(?:\s|<!--[\s\S]*?-->|<!doctype[^>]*>|<html[^>]*>)*(<head\b[^>]*>)/i.exec(html);
  if (match && match[1]) {
    const at = match[0].length;
    return html.slice(0, at) + headInsert + html.slice(at);
  }
  return `<!doctype html><html><head>${headInsert}</head><body>${html}</body></html>`;
}

/** @type {import('../ts/print_hybrid.generated.js').CreatePrintHost} */
export const createPrintHost = (_, rt) => {
  const win = /** @type {any} */ (globalThis.window ?? globalThis);
  const canPrint = typeof win?.print === 'function';
  /** @type {{ id: number, cancel: () => void } | undefined} */
  let active;

  const cancelActive = () => {
    const cur = active;
    active = undefined;
    cur?.cancel();
  };

  /** @param {any} targetWin @param {number} id @param {() => void} cleanup @param {string} jobName @returns {Promise<PrintResult>} */
  function waitForPrintWindow(targetWin, id, cleanup, jobName) {
    return new Promise((resolve, reject) => {
      let settled = false;
      /** @param {unknown} err */
      const done = (err) => {
        if (settled) return;
        settled = true;
        targetWin.removeEventListener?.('beforeprint', onBefore);
        targetWin.removeEventListener?.('afterprint', onAfter);
        if (active?.id === id) active = undefined;
        cleanup();
        if (err) reject(err);
        else resolve({ outcome: 0, jobId: jobName || null });
      };
      const onBefore = () => { /* reactive Printing trait synced by window_env beforeprint */ };
      const onAfter = () => done(null);
      targetWin.addEventListener?.('beforeprint', onBefore);
      targetWin.addEventListener?.('afterprint', onAfter);
      active = { id, cancel: () => done(rt.fail(rt.Cancelled, 'Print cancelled')) };
      try {
        targetWin.focus?.();
        targetWin.print();
        if (typeof targetWin.addEventListener !== 'function') done(null);
      } catch (e) {
        done(rt.fromDomError?.(e, rt.IoError) ?? rt.fail(rt.IoError, String(e)));
      }
    });
  }

  /** Opens a Blob URL in a new tab without `noopener` (which forces `window.open` to return `null`),
   * immediately severs `tab.opener`, then invokes `tab.print()` once navigation finishes.
   * @param {string} url @param {number} id @param {() => void} revoke @param {string} jobName @param {boolean} closeOnDone @returns {Promise<PrintResult>} */
  function printInMobileTab(url, id, revoke, jobName, closeOnDone) {
    const tab = win.open?.(url, '_blank');
    if (!tab) {
      revoke();
      return Promise.reject(rt.fail(rt.PermissionDenied, 'Popup blocked for print tab'));
    }
    try { tab.opener = null; } catch {}
    if (typeof tab.print !== 'function') {
      if (closeOnDone) { try { tab.close?.(); } catch {} }
      revoke();
      return Promise.reject(rt.fail(rt.Unsupported, 'Print tab unavailable'));
    }
    const cleanup = () => {
      if (closeOnDone) { try { tab.close?.(); } catch {} }
      revoke();
    };
    return new Promise((resolve, reject) => {
      let started = false;
      const startPrint = () => {
        if (started) return;
        started = true;
        tab.removeEventListener?.('load', startPrint);
        waitForPrintWindow(tab, id, cleanup, jobName).then(resolve, reject);
      };
      active = {
        id,
        cancel: () => {
          if (started) return;
          started = true;
          if (active?.id === id) active = undefined;
          tab.removeEventListener?.('load', startPrint);
          cleanup();
          reject(rt.fail(rt.Cancelled, 'Print cancelled'));
        },
      };
      tab.addEventListener?.('load', startPrint);
      const href = tab.location?.href;
      const alreadyLoaded = typeof tab.addEventListener !== 'function' ||
        (tab.document?.readyState === 'complete' && Boolean(href) && href !== 'about:blank');
      if (alreadyLoaded) startPrint();
    });
  }

  /** Attaches `onload` and arms `active` BEFORE appending the iframe so `about:blank` never triggers early print and pre-load cancel works.
   * @param {(iframe: any) => void} configure @param {number} id @param {() => void} revoke @param {string} jobName @returns {Promise<PrintResult>} */
  function printInIframe(configure, id, revoke, jobName) {
    return new Promise((resolve, reject) => {
      /** @type {any} */
      let iframe;
      const cleanup = () => {
        if (iframe) {
          iframe.onload = null;
          iframe.onerror = null;
          iframe.remove();
        }
        revoke();
      };
      let started = false;
      /** @param {unknown} err */
      const abortLoad = (err) => {
        if (started) return;
        started = true;
        if (active?.id === id) active = undefined;
        cleanup();
        reject(err);
      };
      const startPrint = () => {
        if (started) return;
        started = true;
        iframe.onload = null;
        iframe.onerror = null;
        const targetWin = iframe.contentWindow;
        if (!targetWin) {
          if (active?.id === id) active = undefined;
          cleanup();
          reject(rt.fail(rt.IoError, 'Unable to initialize print frame'));
          return;
        }
        waitForPrintWindow(targetWin, id, cleanup, jobName).then(resolve, reject);
      };
      try {
        iframe = win.document.createElement('iframe');
        iframe.style.cssText = 'position:fixed;right:0;bottom:0;width:0;height:0;border:0;visibility:hidden';
        configure(iframe);
        active = { id, cancel: () => abortLoad(rt.fail(rt.Cancelled, 'Print cancelled')) };
        iframe.onload = startPrint;
        iframe.onerror = () => abortLoad(rt.fail(rt.IoError, 'Failed to load print document'));
        win.document.body.appendChild(iframe);
      } catch (e) {
        abortLoad(rt.fail(rt.IoError, String(e)));
      }
    });
  }

  /** @param {string} html @param {PrintOptions} options @param {number} id @returns {Promise<PrintResult>} */
  async function printHtml(html, options, id) {
    if (!canPrint) throw rt.fail(rt.Unsupported, 'window.print unavailable');
    if (active) throw rt.fail(rt.InvalidArg, 'A print job is already active');
    if (typeof html !== 'string' || !html.trim() || htmlByteLength(html) > MAX_HTML_BYTES) {
      throw rt.fail(rt.InvalidArg, 'Invalid HTML payload');
    }
    let css;
    try { css = buildPageCss(options); } catch (e) { throw rt.fail(rt.InvalidArg, String(e)); }
    const docHtml = prepareSafePrintHtml(html, css);

    if (isMobileBrowser() || !win.document?.createElement) {
      const url = globalThis.URL?.createObjectURL?.(new Blob([docHtml], { type: 'text/html;charset=utf-8' }));
      if (!url) throw rt.fail(rt.Unsupported, 'URL.createObjectURL unavailable');
      return printInMobileTab(url, id, () => { try { globalThis.URL?.revokeObjectURL?.(url); } catch {} }, options.jobName, true);
    }

    return printInIframe(
      iframe => { iframe.setAttribute?.('sandbox', 'allow-modals allow-same-origin'); iframe.srcdoc = docHtml; },
      id, () => {}, options.jobName,
    );
  }

  /** @param {Uint8Array} pdfBytes @param {PrintOptions} options @param {number} id @returns {Promise<PrintResult>} */
  async function printPdf(pdfBytes, options, id) {
    if (!canPrint) throw rt.fail(rt.Unsupported, 'window.print unavailable');
    if (active) throw rt.fail(rt.InvalidArg, 'A print job is already active');
    if (!isValidPdf(pdfBytes)) throw rt.fail(rt.InvalidArg, 'Invalid PDF payload');
    try { buildPageCss(options); } catch (e) { throw rt.fail(rt.InvalidArg, String(e)); }
    const url = globalThis.URL?.createObjectURL?.(new Blob([new Uint8Array(pdfBytes)], { type: 'application/pdf' }));
    if (!url) throw rt.fail(rt.Unsupported, 'URL.createObjectURL unavailable');
    const revoke = () => { try { globalThis.URL?.revokeObjectURL?.(url); } catch {} };

    if (isMobileBrowser() || !win.document?.createElement) {
      return printInMobileTab(url, id, revoke, options.jobName, false);
    }

    return printInIframe(iframe => { iframe.src = url; }, id, revoke, options.jobName);
  }

  return {
    capabilities: () => ({
      canPrint, supportsPdf: canPrint && typeof globalThis.URL?.createObjectURL === 'function',
      supportsHtml: canPrint, supportsCurrentPage: canPrint, supportsDuplex: false, supportsColorMode: false,
    }),
    printCurrent: async (options, id) => {
      if (!canPrint) throw rt.fail(rt.Unsupported, 'window.print unavailable');
      if (active) throw rt.fail(rt.InvalidArg, 'A print job is already active');
      let css;
      try { css = buildPageCss(options); } catch (e) { throw rt.fail(rt.InvalidArg, String(e)); }
      let styleEl = null;
      if (win.document?.head && win.document?.createElement) {
        styleEl = win.document.createElement('style');
        styleEl.setAttribute(STYLE_ATTR, '1');
        styleEl.textContent = css;
        win.document.head.appendChild(styleEl);
      }
      const prevTitle = win.document?.title;
      if (options.jobName && win.document) win.document.title = options.jobName;
      return waitForPrintWindow(win, id, () => {
        styleEl?.remove?.();
        if (options.jobName && win.document && prevTitle !== undefined) win.document.title = prevTitle;
      }, options.jobName);
    },
    printPdf,
    printHtml,
    cancelActive,
    cancel(id) { if (active?.id === id) cancelActive(); },
    dispose: cancelActive,
  };
};
