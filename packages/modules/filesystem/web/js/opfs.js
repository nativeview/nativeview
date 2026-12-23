// @ts-check
/**
 * OPFS and URI path-validation helpers shared by `js/host.js` and `js/grants.js`.
 */

/** @typedef {import('@nativeview/host').HybridHostRuntime} HybridHostRuntime */

/**
 * Extended `FileSystemFileHandle` with optional Chromium `remove()` method.
 * @typedef {FileSystemFileHandle & {
 *   remove?: (options?: { recursive?: boolean }) => Promise<void>,
 *   queryPermission?: (desc?: { mode?: 'read' | 'readwrite' }) => Promise<string>,
 *   requestPermission?: (desc?: { mode?: 'read' | 'readwrite' }) => Promise<string>,
 * }} NvFileSystemFileHandle
 */

/**
 * Extended `FileSystemDirectoryHandle` with optional Chromium `remove()` / permission methods.
 * @typedef {FileSystemDirectoryHandle & {
 *   remove?: (options?: { recursive?: boolean }) => Promise<void>,
 *   queryPermission?: (desc?: { mode?: 'read' | 'readwrite' }) => Promise<string>,
 *   requestPermission?: (desc?: { mode?: 'read' | 'readwrite' }) => Promise<string>,
 * }} NvFileSystemDirectoryHandle
 */

/** @typedef {NvFileSystemFileHandle | NvFileSystemDirectoryHandle} NvFileSystemHandle */

/**
 * Returns an `ArrayBuffer`-backed view over `data` without copying when already backed by
 * `ArrayBuffer` (required by strict TS `BufferSource` / `BlobPart`).
 * @param {Uint8Array} data
 * @returns {Uint8Array<ArrayBuffer>}
 */
export function toArrayBufferView(data) {
  if (data.buffer instanceof ArrayBuffer) {
    return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  }
  const copy = new Uint8Array(new ArrayBuffer(data.byteLength));
  copy.set(data);
  return copy;
}

/**
 * Converts a thrown value to a `HostError`: an error that already carries a (negative) `ModStatus`
 * passes through, a DOM exception maps by name, and everything else (quota, `TypeMismatchError`,
 * lock and state errors) is `IoError`, as on the native leaves. An `AbortError` here is the browser
 * giving up on the I/O, not the app cancelling, so it is an `IoError` too.
 * @param {HybridHostRuntime} rt
 * @param {unknown} err
 */
export function toHostError(rt, err) {
  // `DOMException.code` is a legacy constant >= 0, so only host errors have a negative code.
  if (err instanceof Error && 'code' in err && typeof err.code === 'number' && err.code < 0) return err;
  if (isAbortError(err)) return rt.fail(rt.IoError, 'the browser aborted the operation');
  return rt.fromDomError(err, rt.IoError);
}

/**
 * @param {unknown} err
 * @returns {boolean}
 */
export function isAbortError(err) {
  return err !== null && typeof err === 'object' && 'name' in err && err.name === 'AbortError';
}

/**
 * Validates that a raw segment has no NUL, traversal (`..`), or separator characters.
 * @param {HybridHostRuntime} rt
 * @param {string} raw
 * @returns {string}
 */
export function decodePathSegment(rt, raw) {
  if (raw.length === 0 || raw.includes('\0') || raw.includes('\\') || raw === '.' || raw === '..') {
    throw rt.fail(rt.InvalidArg, `invalid path segment: ${raw}`);
  }
  let decoded;
  try {
    decoded = decodeURIComponent(raw);
  } catch {
    throw rt.fail(rt.InvalidArg, `malformed percent-encoding in segment: ${raw}`);
  }
  if (
    decoded.length === 0 ||
    decoded.includes('\0') ||
    decoded.includes('/') ||
    decoded.includes('\\') ||
    decoded === '.' ||
    decoded === '..'
  ) {
    throw rt.fail(rt.InvalidArg, `disallowed path segment: ${raw}`);
  }
  return decoded;
}

/**
 * Validates a filesystem URI: rejects empty strings, NUL bytes, backslashes, and `..` traversal
 * segments (raw or percent-encoded).
 * @param {HybridHostRuntime} rt
 * @param {string} uri
 * @returns {string}
 */
export function validateUri(rt, uri) {
  if (typeof uri !== 'string' || uri.length === 0) {
    throw rt.fail(rt.InvalidArg, 'filesystem URI must be a non-empty string');
  }
  if (uri.includes('\0') || uri.includes('\\')) {
    throw rt.fail(rt.InvalidArg, 'filesystem URI must not contain NUL bytes or backslashes');
  }
  const schemeSep = uri.indexOf('://');
  const tail = schemeSep >= 0 ? uri.slice(schemeSep + 3) : uri;
  for (const part of tail.split('/')) {
    if (part === '..') {
      throw rt.fail(rt.InvalidArg, 'filesystem URI must not contain path traversal segments');
    }
    if (part.includes('%')) {
      let decoded;
      try {
        decoded = decodeURIComponent(part);
      } catch {
        throw rt.fail(rt.InvalidArg, 'filesystem URI contains malformed percent-encoding');
      }
      if (
        decoded === '..' ||
        decoded.includes('\0') ||
        decoded.includes('\\') ||
        decoded.includes('/')
      ) {
        throw rt.fail(rt.InvalidArg, 'filesystem URI contains disallowed encoded traversal');
      }
    }
  }
  return uri;
}

/**
 * Decodes the `/`-separated path below a URI root. One trailing slash marks the URI as naming a
 * directory (`isDir`).
 * @param {HybridHostRuntime} rt
 * @param {string} rawPath
 * @returns {{ segments: Array<string>, isDir: boolean }}
 */
export function parsePath(rt, rawPath) {
  const isDir = rawPath.endsWith('/');
  const path = isDir ? rawPath.slice(0, -1) : rawPath;
  if (path.length === 0) return { segments: [], isDir: true };
  return { segments: path.split('/').map((part) => decodePathSegment(rt, part)), isDir };
}

/**
 * Percent-encodes decoded path segments back into a URI path.
 * @param {Array<string>} segments
 * @returns {string}
 */
export function encodePath(segments) {
  return segments.map(encodeURIComponent).join('/');
}

/**
 * Checks for OPFS with async writes. Safari 15.2 to 18 has the directory API but no
 * `createWritable`, so app storage cannot be written there from the page.
 * @returns {boolean}
 */
export function hasOpfsSupport() {
  const g = /** @type {{ navigator?: { storage?: { getDirectory?: unknown } }, FileSystemFileHandle?: { prototype: object } }} */ (
    globalThis
  );
  return (
    typeof g.navigator?.storage?.getDirectory === 'function' &&
    g.FileSystemFileHandle !== undefined &&
    'createWritable' in g.FileSystemFileHandle.prototype
  );
}

/**
 * Returns the origin's OPFS root directory handle.
 * @param {HybridHostRuntime} rt
 * @returns {Promise<FileSystemDirectoryHandle>}
 */
export async function getOpfsRoot(rt) {
  if (!hasOpfsSupport()) {
    throw rt.fail(rt.Unsupported, 'writable OPFS (navigator.storage.getDirectory) is unavailable');
  }
  return navigator.storage.getDirectory();
}

/**
 * Walks `segments` below `rootDir` and returns the parent directory and the final name.
 * @param {FileSystemDirectoryHandle} rootDir
 * @param {Array<string>} segments
 * @param {boolean} create Creates missing intermediate directories.
 * @returns {Promise<{ dir: FileSystemDirectoryHandle, name: string }>}
 */
async function openParent(rootDir, segments, create) {
  let dir = rootDir;
  for (const seg of segments.slice(0, -1)) dir = await dir.getDirectoryHandle(seg, { create });
  return { dir, name: /** @type {string} */ (segments[segments.length - 1]) };
}

/**
 * Resolves a file nested under `rootDir`; `create` also creates missing parent directories.
 * @param {FileSystemDirectoryHandle} rootDir
 * @param {Array<string>} segments
 * @param {boolean} create
 * @returns {Promise<FileSystemFileHandle>}
 */
export async function openFile(rootDir, segments, create) {
  const { dir, name } = await openParent(rootDir, segments, create);
  return dir.getFileHandle(name, { create });
}

/**
 * Deletes a file nested under `rootDir`, never a directory.
 * @param {FileSystemDirectoryHandle} rootDir
 * @param {Array<string>} segments
 * @returns {Promise<void>}
 */
export async function removeFile(rootDir, segments) {
  const { dir, name } = await openParent(rootDir, segments, false);
  // `removeEntry` also deletes empty directories; resolving a file first makes a directory fail
  // with `TypeMismatchError`.
  await dir.getFileHandle(name, { create: false });
  await dir.removeEntry(name);
}

/**
 * Reads a `File` without copying the buffer the browser hands out.
 * @param {File} file
 * @returns {Promise<Uint8Array>}
 */
export async function readBlob(file) {
  return new Uint8Array(await file.arrayBuffer());
}

/**
 * Replaces the contents of `handle` with `data`. The browser writes to a swap file, so a failed
 * write leaves the previous contents intact.
 * @param {FileSystemFileHandle} handle
 * @param {Uint8Array} data
 * @returns {Promise<void>}
 */
export async function writeHandle(handle, data) {
  const writable = await handle.createWritable();
  try {
    await writable.write(toArrayBufferView(data));
    await writable.close();
  } catch (err) {
    await writable.abort().catch(() => {});
    throw err;
  }
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
