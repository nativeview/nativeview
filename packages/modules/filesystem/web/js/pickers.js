// @ts-check
/**
 * File-picker filter normalization, DOM `<input type="file">` fallback, and `<a download>` helper
 * for `js/host.js`.
 */

import { toArrayBufferView } from './opfs.js';

/** @typedef {import('../ts/filesystem_hybrid.generated.js').FileFilter} FileFilter */
/** @typedef {import('../ts/filesystem_hybrid.generated.js').FilePickerOptions} FilePickerOptions */
/** @typedef {import('@nativeview/host').HybridHostRuntime} HybridHostRuntime */
/** @typedef {import('./opfs.js').NvFileSystemFileHandle} NvFileSystemFileHandle */
/** @typedef {import('./opfs.js').NvFileSystemDirectoryHandle} NvFileSystemDirectoryHandle */
/** @typedef {import('./opfs.js').NvFileSystemHandle} NvFileSystemHandle */

/**
 * @typedef {{
 *   description?: string,
 *   accept: Record<string, Array<string>>,
 * }} FsaPickerAcceptType
 */

/**
 * @typedef {{
 *   showOpenFilePicker?: (opts?: {
 *     multiple?: boolean,
 *     types?: Array<FsaPickerAcceptType>,
 *     excludeAcceptAllOption?: boolean,
 *     startIn?: string | FileSystemHandle,
 *   }) => Promise<Array<NvFileSystemFileHandle>>,
 *   showDirectoryPicker?: (opts?: {
 *     mode?: 'read' | 'readwrite',
 *     startIn?: string | FileSystemHandle,
 *   }) => Promise<NvFileSystemDirectoryHandle>,
 *   showSaveFilePicker?: (opts?: {
 *     suggestedName?: string,
 *     types?: Array<FsaPickerAcceptType>,
 *     excludeAcceptAllOption?: boolean,
 *     startIn?: string | FileSystemHandle,
 *   }) => Promise<NvFileSystemFileHandle>,
 * }} FsaGlobals
 */

/**
 * @typedef {
 *   | { kind: 'fsa-file', handle: NvFileSystemFileHandle, name: string, baseUri: string }
 *   | { kind: 'fsa-dir', handle: NvFileSystemDirectoryHandle, name: string, baseUri: string }
 *   | { kind: 'dom-file', file: File, name: string, baseUri: string }
 *   | { kind: 'dom-dir', files: Map<string, File>, name: string, baseUri: string }
 *   | { kind: 'download', name: string, baseUri: string }
 * } RegisteredEntry
 */

export const NV_FILE_PREFIX = 'nv-file://';
export const NV_DOWNLOAD_PREFIX = 'nv-download://';

/** @type {Record<string, string>} */
const EXT_TO_MIME = {
  txt: 'text/plain',
  md: 'text/markdown',
  csv: 'text/csv',
  html: 'text/html',
  htm: 'text/html',
  css: 'text/css',
  js: 'text/javascript',
  mjs: 'text/javascript',
  json: 'application/json',
  xml: 'application/xml',
  pdf: 'application/pdf',
  zip: 'application/zip',
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  webp: 'image/webp',
  gif: 'image/gif',
  svg: 'image/svg+xml',
  mp3: 'audio/mpeg',
  wav: 'audio/wav',
  mp4: 'video/mp4',
  webm: 'video/webm',
};

const WELL_KNOWN_DIRS = new Set(['desktop', 'documents', 'downloads', 'music', 'pictures', 'videos']);

/**
 * Object URLs stay alive this long after the click: Safari and Firefox start reading the blob
 * asynchronously, and revoking earlier cancels the download.
 */
export const DOWNLOAD_URL_TTL_MS = 60_000;

/**
 * Browsers expose the File System Access pickers in cross-origin iframes but reject every call
 * there, so such frames use the DOM fallbacks.
 * @returns {boolean}
 */
function inCrossOriginFrame() {
  try {
    void globalThis.top?.location.href;
    return false;
  } catch {
    return true;
  }
}

/** @returns {FsaGlobals} The File System Access pickers this page may call. */
export function fsaPickers() {
  return inCrossOriginFrame() ? {} : /** @type {FsaGlobals} */ (globalThis);
}

/** @returns {Document | null} */
export function getDocument() {
  return /** @type {{ document?: Document }} */ (globalThis).document ?? null;
}

/** @returns {boolean} Whether `<input type="file">` can pick directories. */
export function hasDomDirectoryPicker() {
  const doc = getDocument();
  return doc !== null && 'webkitdirectory' in doc.createElement('input');
}

/**
 * Extracts a safe file name from a suggested name or path.
 * @param {string | null | undefined} raw
 * @param {string} fallback
 * @returns {string}
 */
export function sanitizeFileName(raw, fallback) {
  if (typeof raw !== 'string') return fallback;
  const trimmed = raw.trim().replace(/[\0\r\n]/g, '');
  if (!trimmed) return fallback;
  const parts = trimmed.split(/[/\\]/).filter((p) => p.length > 0 && p !== '.' && p !== '..');
  const last = parts[parts.length - 1];
  return last && last.length > 0 ? last : fallback;
}

/**
 * Normalizes one filter extension entry (`"png"`, `".png"`, `"*.png"` -> `"png"`).
 * @param {string} raw
 * @returns {{ ext?: string, mime?: string, wildcard?: boolean } | null}
 */
function normalizeFilterItem(raw) {
  const trimmed = String(raw ?? '').trim().toLowerCase();
  if (!trimmed || trimmed === '*' || trimmed === '*.*' || trimmed === '*/*') {
    return { wildcard: true };
  }
  if (trimmed.includes('/')) {
    if (/^[a-z0-9.+-]+\/[a-z0-9.+*-]+$/.test(trimmed)) {
      return { mime: trimmed };
    }
    return null;
  }
  let ext = trimmed;
  if (ext.startsWith('*.')) ext = ext.slice(2);
  if (ext.startsWith('.')) ext = ext.slice(1);
  if (!/^[a-z0-9][a-z0-9.+_-]*$/.test(ext) || ext.endsWith('.')) return null;
  return { ext };
}

/** Suffixes `show*FilePicker` accepts; any other suffix makes the whole call throw `TypeError`. */
const FSA_SUFFIX = /^\.[a-z0-9.+]{1,15}$/;

/**
 * Maps `FileFilter[]` to File System Access `types`. A filter with an extension the browser cannot
 * express is dropped as a whole, so matching files stay selectable under "All files".
 * @param {Array<FileFilter>} filters
 * @returns {Array<FsaPickerAcceptType> | undefined}
 */
export function buildFsaTypes(filters) {
  /** @type {Array<FsaPickerAcceptType>} */
  const types = [];
  for (const filter of filters) {
    /** @type {Record<string, Array<string>>} */
    const accept = {};
    let expressible = true;
    for (const rawExt of filter.extensions) {
      const item = normalizeFilterItem(rawExt);
      if (!item) continue;
      const suffix = item.ext ? `.${item.ext}` : undefined;
      if (item.wildcard || (suffix && !FSA_SUFFIX.test(suffix))) {
        expressible = false;
        break;
      }
      const mime = item.mime ?? EXT_TO_MIME[item.ext ?? ''] ?? 'application/octet-stream';
      const list = (accept[mime] ??= []);
      if (suffix && !list.includes(suffix)) list.push(suffix);
    }
    if (expressible && Object.keys(accept).length > 0) {
      types.push({ description: filter.name || 'Files', accept });
    }
  }
  return types.length > 0 ? types : undefined;
}

/**
 * Maps `FileFilter[]` to an HTML `<input accept="...">` attribute value.
 * @param {Array<FileFilter>} filters
 * @returns {string}
 */
export function buildDomAccept(filters) {
  /** @type {Array<string>} */
  const tokens = [];
  for (const filter of filters) {
    for (const rawExt of filter.extensions) {
      const item = normalizeFilterItem(rawExt);
      if (!item) continue;
      if (item.wildcard) return '';
      if (item.ext) {
        const dotted = `.${item.ext}`;
        if (!tokens.includes(dotted)) tokens.push(dotted);
      } else if (item.mime) {
        if (!tokens.includes(item.mime)) tokens.push(item.mime);
      }
    }
  }
  return tokens.join(',');
}

/**
 * Resolves `initialDir` to an FSA `startIn` well-known directory name or registered handle.
 * @param {string | null | undefined} initialDir
 * @param {Map<string, RegisteredEntry>} entries
 * @returns {string | FileSystemHandle | undefined}
 */
export function resolveStartIn(initialDir, entries) {
  if (typeof initialDir !== 'string' || initialDir.trim().length === 0) return undefined;
  const trimmed = initialDir.trim();
  if (trimmed.startsWith(NV_FILE_PREFIX)) {
    const id = trimmed.slice(NV_FILE_PREFIX.length).split('/')[0];
    const entry = id ? entries.get(id) : undefined;
    if (entry && (entry.kind === 'fsa-file' || entry.kind === 'fsa-dir')) {
      return entry.handle;
    }
    return undefined;
  }
  const lower = trimmed.toLowerCase().replace(/\/+$/, '');
  const tail = lower.includes('/') ? lower.slice(lower.lastIndexOf('/') + 1) : lower;
  if (WELL_KNOWN_DIRS.has(tail)) {
    return tail;
  }
  return undefined;
}

/**
 * Fails with `PermissionDenied` outside a click or key press, as the File System Access pickers do.
 * @param {HybridHostRuntime} rt
 */
export function requireUserGesture(rt) {
  if (navigator.userActivation?.isActive === false) {
    throw rt.fail(rt.PermissionDenied, 'file pickers must be opened from a user gesture');
  }
}

/**
 * Hidden `<input type="file">` fallback for Firefox, Safari, and cross-origin frames. Resolves with
 * the chosen files, or an empty list when the user dismisses the dialog.
 * @param {HybridHostRuntime} rt
 * @param {FilePickerOptions} opts
 * @param {AbortSignal} signal
 * @returns {Promise<Array<File>>}
 */
export function pickViaDomInput(rt, opts, signal) {
  const doc = getDocument();
  if (!doc || (opts.pickDirectories && !hasDomDirectoryPicker())) {
    throw rt.fail(rt.Unsupported, 'no browser file picker API is available');
  }
  // Without a user gesture browsers ignore `click()` and fire no event, which would never settle.
  requireUserGesture(rt);
  return new Promise((resolve) => {
    const input = doc.createElement('input');
    input.type = 'file';
    input.style.display = 'none';
    input.multiple = opts.allowMultiple;
    if (opts.pickDirectories) input.webkitdirectory = true;
    else input.accept = buildDomAccept(opts.filters);
    const settle = () => {
      input.remove();
      resolve(Array.from(input.files ?? []));
    };
    input.addEventListener('change', settle, { once: true });
    input.addEventListener('cancel', settle, { once: true });
    signal.addEventListener('abort', () => input.remove(), { once: true });
    doc.body.appendChild(input);
    input.click();
  });
}

/**
 * Starts a browser download of `data` via `Blob` + `<a download>`.
 * @param {HybridHostRuntime} rt
 * @param {string} fileName
 * @param {Uint8Array} data
 */
export function triggerBrowserDownload(rt, fileName, data) {
  const doc = getDocument();
  if (!doc) throw rt.fail(rt.Unsupported, 'browser downloads are unavailable');
  const blob = new Blob([toArrayBufferView(data)], { type: 'application/octet-stream' });
  const url = URL.createObjectURL(blob);
  const anchor = doc.createElement('a');
  anchor.href = url;
  anchor.download = fileName;
  anchor.style.display = 'none';
  doc.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  setTimeout(() => URL.revokeObjectURL(url), DOWNLOAD_URL_TTL_MS);
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
