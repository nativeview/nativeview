// @ts-check
/** @typedef {import('../ts/drag_out_hybrid.generated.js').DragOperation} DragOperation */
/** @typedef {import('../ts/drag_out_hybrid.generated.js').DragItemKind} DragItemKind */
/** @typedef {import('../ts/drag_out_hybrid.generated.js').DragPreviewKind} DragPreviewKind */
/** @typedef {import('../ts/drag_out_hybrid.generated.js').DragOutPhase} DragOutPhase */
/** @typedef {import('../ts/drag_out_hybrid.generated.js').DragOutCapabilities} DragOutCapabilities */
/** @typedef {import('../ts/drag_out_hybrid.generated.js').DragOutRequest} DragOutRequest */
/** @typedef {import('../ts/drag_out_hybrid.generated.js').DragOutResult} DragOutResult */
/** @typedef {import('../ts/drag_out_hybrid.generated.js').DragPreview} DragPreview */

const OP_NONE = /** @type {DragOperation} */ (0);
const OP_COPY = /** @type {DragOperation} */ (1);
const OP_MOVE = /** @type {DragOperation} */ (2);
const OP_LINK = /** @type {DragOperation} */ (3);
const KIND_TEXT = /** @type {DragItemKind} */ (1);
const KIND_URI = /** @type {DragItemKind} */ (2);
const KIND_FILE = /** @type {DragItemKind} */ (3);
const KIND_IMAGE = /** @type {DragItemKind} */ (4);
const KIND_BYTES = /** @type {DragItemKind} */ (5);
const PREVIEW_RGBA = /** @type {DragPreviewKind} */ (1);
const PREVIEW_ENCODED = /** @type {DragPreviewKind} */ (2);
const PREVIEW_BADGE = /** @type {DragPreviewKind} */ (3);
const PHASE_STARTED = /** @type {DragOutPhase} */ (1);
const PHASE_ENDED = /** @type {DragOutPhase} */ (3);
const PHASE_CANCELLED = /** @type {DragOutPhase} */ (4);
const MIME_RE = /^[A-Za-z0-9!#$&^_.+-]{1,63}\/[A-Za-z0-9!#$&^_.+-]{1,63}$/;

/** @param {number} mask */
function effectAllowedFromMask(mask) {
  const c = (mask & 1) !== 0, m = (mask & 2) !== 0, l = (mask & 4) !== 0;
  if (c && m && l) return 'all';
  if (c && m) return 'copyMove';
  if (c && l) return 'copyLink';
  if (m && l) return 'linkMove';
  return c ? 'copy' : m ? 'move' : l ? 'link' : 'none';
}

/** @param {string | undefined} dropEffect @returns {DragOperation} */
function opFromDropEffect(dropEffect) {
  const s = String(dropEffect ?? '').toLowerCase();
  return s === 'copy' ? OP_COPY : s === 'move' ? OP_MOVE : s === 'link' ? OP_LINK : OP_NONE;
}

/** @param {string} uri */
function isAllowedUri(uri) {
  if (!uri || /[\s\x00-\x1f\x7f]/.test(uri)) return false;
  const low = uri.toLowerCase();
  if (low.startsWith('https://')) return uri.length > 8 && !'/?#'.includes(uri.charAt(8));
  if (low.startsWith('http://')) return uri.length > 7 && !'/?#'.includes(uri.charAt(7));
  return low.startsWith('mailto:') && uri.length > 7;
}

/** @param {string} name */
function isSafeDownloadName(name) {
  return Boolean(name) && name.length <= 255 && name !== '.' && name !== '..' && !/[\/\\:\x00-\x1f\x7f]/.test(name);
}

/** @type {any} */
let activeDragStartEvent = null;

/** @param {any} event */
export function setActiveDragStartEvent(event) {
  activeDragStartEvent = event;
}

/** @type {import('../ts/drag_out_hybrid.generated.js').CreateDragOutHost} */
export const createDragOutHost = (events, rt) => {
  const win = /** @type {any} */ (globalThis.window ?? globalThis);
  const doc = /** @type {any} */ (globalThis.document);
  let nextSessionId = 1;
  /** @type {{ sessionId: number, cleanup: () => void } | null} */
  let activeSession = null;

  /** @type {DragOutCapabilities} */
  const capabilities = Object.freeze({
    supportsDragOut: Boolean(doc || win),
    supportsFiles: typeof File === 'function',
    supportsImages: typeof Blob === 'function',
    supportsCustomPreview: Boolean(doc?.createElement),
    supportsMultiItem: true,
    requiresPointerGesture: true,
    reserved0: 0,
    reserved1: 0,
  });

  /** @param {string} msg */
  function invalidArg(msg) {
    return rt?.fail ? rt.fail(rt.InvalidArg, msg) : new Error(msg);
  }
  /** @param {string} msg */
  function unsupported(msg) {
    return rt?.fail ? rt.fail(rt.Unsupported, msg) : new Error(msg);
  }

  /** @param {any} dt @param {DragPreview | null} preview @param {number} itemCount @param {Array<() => void>} cleanups */
  function applyPreview(dt, preview, itemCount, cleanups) {
    if (!preview || !dt?.setDragImage || !doc?.createElement) return;
    const hx = Math.round(preview.hotspotX ?? 0);
    const hy = Math.round(preview.hotspotY ?? 0);
    if (preview.kind === PREVIEW_RGBA && preview.width > 0 && preview.height > 0) {
      if (preview.bytes.length !== preview.width * preview.height * 4) throw invalidArg('RGBA preview size mismatch');
      const canvas = doc.createElement('canvas');
      canvas.width = preview.width;
      canvas.height = preview.height;
      const ctx = canvas.getContext?.('2d');
      if (ctx && typeof ImageData === 'function') {
        const clamped = new Uint8ClampedArray(preview.bytes.length);
        clamped.set(preview.bytes);
        ctx.putImageData(new ImageData(clamped, preview.width, preview.height), 0, 0);
      }
      dt.setDragImage(canvas, hx, hy);
      return;
    }
    if (preview.kind === PREVIEW_ENCODED && preview.bytes.length > 0 && typeof Blob === 'function') {
      const mime = preview.mimeType || 'image/png';
      if (!MIME_RE.test(mime) || !mime.toLowerCase().startsWith('image/')) throw invalidArg('Invalid preview MIME');
      const img = doc.createElement('img');
      const blob = new Blob([/** @type {BlobPart} */ (preview.bytes)], { type: mime });
      const url = typeof URL?.createObjectURL === 'function' ? URL.createObjectURL(blob) : '';
      if (url) {
        img.src = url;
        cleanups.push(() => URL.revokeObjectURL?.(url));
      }
      if (preview.width > 0) img.width = preview.width;
      if (preview.height > 0) img.height = preview.height;
      // `setDragImage` must run synchronously inside `dragstart`; skip encoded previews that are not already decoded.
      if (img.complete === true && (img.naturalWidth ?? 0) > 0) dt.setDragImage(img, hx, hy);
      return;
    }
    if (preview.kind === PREVIEW_BADGE && preview.label) {
      const pill = doc.createElement('div');
      const badge = preview.badgeCount > 0 ? preview.badgeCount : itemCount > 1 ? itemCount : 0;
      pill.textContent = badge > 1 ? `${preview.label} (${badge})` : String(preview.label);
      if (pill.style) {
        Object.assign(pill.style, {
          position: 'fixed', top: '-9999px', left: '-9999px', pointerEvents: 'none',
          padding: '6px 12px', borderRadius: '999px', background: 'rgba(24,24,27,0.92)',
          color: '#ffffff', font: '500 13px system-ui, -apple-system, sans-serif',
        });
      }
      doc.body?.appendChild?.(pill);
      dt.setDragImage(pill, hx, hy);
      cleanups.push(() => pill.remove?.());
    }
  }

  /** @param {any} dt @param {DragOutRequest} request @param {Array<() => void>} cleanups */
  function populateDataTransfer(dt, request, cleanups) {
    dt.effectAllowed = effectAllowedFromMask(request.allowedOperations ?? 7);
    /** @type {string[]} */ const uris = [];
    /** @type {string[]} */ const texts = [];
    for (const item of request.items) {
      if (item.mimeType && !MIME_RE.test(item.mimeType)) throw invalidArg('Invalid MIME type');
      if (item.kind === KIND_TEXT && item.text) {
        const mime = item.mimeType || 'text/plain';
        dt.setData?.(mime, item.text);
        if (mime === 'text/plain') texts.push(item.text);
      } else if (item.kind === KIND_URI && item.text) {
        if (!isAllowedUri(item.text)) throw invalidArg('Disallowed drag URI scheme');
        uris.push(item.text);
      } else if (item.kind === KIND_FILE && (!item.bytes || item.bytes.length === 0)) {
        throw unsupported('Web drag-out cannot export a path-only file');
      } else if (item.kind === KIND_IMAGE || item.kind === KIND_BYTES || item.kind === KIND_FILE) {
        const mime = item.mimeType || 'application/octet-stream';
        const filename = item.filename || (item.kind === KIND_IMAGE ? 'image.png' : 'download.bin');
        if (!isSafeDownloadName(filename)) throw invalidArg('Invalid filename');
        if (item.bytes.length > 0 && typeof Blob === 'function') {
          const part = /** @type {BlobPart} */ (item.bytes);
          if (typeof File === 'function' && dt.items?.add) {
            try { dt.items.add(new File([part], filename, { type: mime })); } catch {}
          }
          if (typeof URL?.createObjectURL === 'function') {
            const url = URL.createObjectURL(new Blob([part], { type: mime }));
            dt.setData?.('DownloadURL', `${mime}:${filename}:${url}`);
            cleanups.push(() => URL.revokeObjectURL?.(url));
          }
        }
      }
    }
    if (uris.length > 0) {
      dt.setData?.('text/uri-list', uris.join('\r\n'));
      const first = uris[0];
      if (texts.length === 0 && first !== undefined) dt.setData?.('text/plain', first);
    }
    applyPreview(dt, request.preview, request.items.length, cleanups);
  }

  return {
    capabilities: () => capabilities,
    startDrag: (request) =>
      new Promise((resolve, reject) => {
        const ev = activeDragStartEvent;
        activeDragStartEvent = null;
        const dt = ev?.dataTransfer;
        if (!dt) return reject(invalidArg('Web drag-out requires an active HTML5 dragstart event'));
        const sessionId = nextSessionId++;
        /** @type {Array<() => void>} */
        const cleanups = [];
        const runCleanups = () => { while (cleanups.length) { try { cleanups.pop()?.(); } catch {} } };
        try {
          populateDataTransfer(dt, request, cleanups);
        } catch (err) {
          runCleanups();
          reject(err);
          return;
        }
        events.sessionChanged(Object.freeze({
          sessionId, phase: PHASE_STARTED, operation: OP_NONE, reserved0: 0, reserved1: 0,
          screenX: request.originX ?? 0, screenY: request.originY ?? 0,
        }));
        const target = ev.target ?? win;
        const finish = (/** @type {any} */ endEv, forcedCancel = false) => {
          if (!activeSession || activeSession.sessionId !== sessionId) return;
          activeSession = null;
          target?.removeEventListener?.('dragend', onDragEnd);
          runCleanups();
          const op = forcedCancel ? OP_NONE : opFromDropEffect(endEv?.dataTransfer?.dropEffect);
          const accepted = !forcedCancel && op !== OP_NONE;
          events.sessionChanged(Object.freeze({
            sessionId, phase: accepted ? PHASE_ENDED : PHASE_CANCELLED, operation: op, reserved0: 0, reserved1: 0,
            screenX: endEv?.screenX ?? request.originX ?? 0, screenY: endEv?.screenY ?? request.originY ?? 0,
          }));
          resolve(Object.freeze({ sessionId, operation: op, accepted, cancelled: !accepted, reserved0: 0 }));
        };
        /** @param {any} endEv */
        const onDragEnd = (endEv) => finish(endEv, false);
        target?.addEventListener?.('dragend', onDragEnd, { once: true });
        activeSession = { sessionId, cleanup: () => finish(null, true) };
      }),
    cancelDrag: () => { if (!activeSession) return false; activeSession.cleanup(); return true; },
    cancel: () => { activeSession?.cleanup(); },
    dispose() { activeSession?.cleanup(); activeDragStartEvent = null; },
  };
};
