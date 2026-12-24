// @ts-check
/**
 * Browser implementation of the `Filesystem` hybrid module (`impl = "host"`), bound to Rust by
 * `nativeview_filesystem::export_filesystem_web_host!` and type-checked against the generated
 * `FilesystemProvider` (`web_host_js_typecheck`, [INV:web-host-generated-bindings]).
 */

import {
  encodePath,
  getOpfsRoot,
  hasOpfsSupport,
  isAbortError,
  openFile,
  parsePath,
  readBlob,
  removeFile,
  toHostError,
  validateUri,
  writeHandle,
} from './opfs.js';
import {
  ACCESS_READ,
  GRANT_DENIED,
  GRANT_GRANTED,
  GRANT_PROMPT,
  GRANT_UNSUPPORTED,
  GrantStore,
  accessModeToPermission,
  getIndexedDb,
  handlePermission,
} from './grants.js';
import {
  NV_DOWNLOAD_PREFIX,
  NV_FILE_PREFIX,
  buildFsaTypes,
  fsaPickers,
  getDocument,
  hasDomDirectoryPicker,
  pickViaDomInput,
  requireUserGesture,
  resolveStartIn,
  sanitizeFileName,
  triggerBrowserDownload,
} from './pickers.js';

/** @typedef {import('../ts/filesystem_hybrid.generated.js').FilesystemProvider} FilesystemProvider */
/** @typedef {import('../ts/filesystem_hybrid.generated.js').FilesystemCapabilities} FilesystemCapabilities */
/** @typedef {import('../ts/filesystem_hybrid.generated.js').FilePickerOptions} FilePickerOptions */
/** @typedef {import('../ts/filesystem_hybrid.generated.js').SaveFileOptions} SaveFileOptions */
/** @typedef {import('../ts/filesystem_hybrid.generated.js').StandardPathKind} StandardPathKind */
/** @typedef {import('../ts/filesystem_hybrid.generated.js').AccessMode} AccessMode */
/** @typedef {import('../ts/filesystem_hybrid.generated.js').GrantState} GrantState */
/** @typedef {import('@nativeview/host').HybridHostRuntime} HybridHostRuntime */
/** @typedef {import('./opfs.js').NvFileSystemHandle} NvFileSystemHandle */
/** @typedef {import('./pickers.js').RegisteredEntry} RegisteredEntry */

const OPFS_PREFIX = 'opfs://';

/** `StandardPathKind` -> OPFS directory. `Documents` and `Downloads` have no browser equivalent. */
/** @type {Readonly<Record<number, string>>} */
const OPFS_DIRS = { 1: 'data', 2: 'cache', 3: 'config', 4: 'temp' };
const PATH_DOCUMENTS = 5;
const PATH_DOWNLOADS = 6;

/**
 * What a URI names: a path inside the origin's private storage, or a picked entry plus a path
 * below it (`segments` is empty for the entry itself).
 * @typedef {{
 *   entry: RegisteredEntry | null,
 *   id: string,
 *   segments: Array<string>,
 *   isDir: boolean,
 * }} Target
 */

/** @implements {FilesystemProvider} */
class WebFilesystemHost {
  /** @param {HybridHostRuntime} rt */
  constructor(rt) {
    this.rt = rt;
    /** @type {Map<string, RegisteredEntry>} */
    this.entries = new Map();
    /** @type {Map<number, AbortController>} */
    this.pending = new Map();
    this.nextEntryId = 1;
    this.grantStore = new GrantStore(rt);
    /** `nv-grant://` token -> entry URI, so repeated `resolveGrant` calls reuse one entry. */
    /** @type {Map<string, string>} */
    this.resolvedGrants = new Map();
  }

  /**
   * Registers a picked entry and returns its URI.
   * @param {string} rawName
   * @param {(name: string, baseUri: string) => RegisteredEntry} build
   * @param {string} [prefix]
   * @returns {string}
   */
  register(rawName, build, prefix = NV_FILE_PREFIX) {
    const id = String(this.nextEntryId);
    this.nextEntryId += 1;
    const name = sanitizeFileName(rawName, 'untitled');
    const entry = build(name, `${prefix}${id}/${encodeURIComponent(name)}`);
    this.entries.set(id, entry);
    return entry.baseUri;
  }

  /**
   * @param {NvFileSystemHandle} handle
   * @returns {string}
   */
  registerHandle(handle) {
    return this.register(handle.name, (name, baseUri) =>
      handle.kind === 'directory'
        ? { kind: 'fsa-dir', handle, name, baseUri }
        : { kind: 'fsa-file', handle, name, baseUri },
    );
  }

  /**
   * Registers the files of an `<input webkitdirectory>` as one read-only directory.
   * @param {Array<File>} files
   * @returns {string}
   */
  registerDomDirectory(files) {
    const root = files[0]?.webkitRelativePath.split('/')[0] ?? '';
    const byPath = new Map(files.map((f) => [f.webkitRelativePath.slice(root.length + 1), f]));
    return this.register(root, (name, baseUri) => ({ kind: 'dom-dir', files: byPath, name, baseUri }));
  }

  /**
   * Resolves a URI from `standardPath`, a picker, or `resolveGrant`.
   * @param {string} uri
   * @returns {Target}
   */
  resolve(uri) {
    const { rt } = this;
    validateUri(rt, uri);
    if (uri.startsWith(OPFS_PREFIX)) {
      const { segments, isDir } = parsePath(rt, uri.slice(OPFS_PREFIX.length));
      if (segments.length === 0) throw rt.fail(rt.InvalidArg, 'opfs:// URI requires a root directory');
      return { entry: null, id: '', segments, isDir: isDir || segments.length === 1 };
    }
    const prefix = [NV_FILE_PREFIX, NV_DOWNLOAD_PREFIX].find((p) => uri.startsWith(p));
    if (!prefix) throw rt.fail(rt.Unsupported, `unsupported URI scheme: ${uri}`);
    const id = uri.slice(prefix.length).split('/', 1)[0] ?? '';
    const entry = this.entries.get(id);
    if (!entry || (uri !== entry.baseUri && !uri.startsWith(`${entry.baseUri}/`))) {
      throw rt.fail(rt.NotFound, `unknown filesystem handle URI: ${uri}`);
    }
    const isEntryDir = entry.kind === 'fsa-dir' || entry.kind === 'dom-dir';
    if (uri === entry.baseUri) return { entry, id, segments: [], isDir: isEntryDir };
    const { segments, isDir } = parsePath(rt, uri.slice(entry.baseUri.length + 1));
    if (!isEntryDir) throw rt.fail(rt.IoError, `not a directory: ${entry.baseUri}`);
    return { entry, id, segments, isDir };
  }

  /**
   * Resolves a URI for file I/O. A URI that names a directory is an `IoError` on every platform.
   * @param {string} uri
   * @returns {Target}
   */
  resolveFile(uri) {
    const target = this.resolve(uri);
    if (target.isDir) throw this.rt.fail(this.rt.IoError, `URI names a directory: ${uri}`);
    return target;
  }

  /**
   * Opens the file handle of a target backed by OPFS or a File System Access handle, or returns
   * `null` for the read-only and write-only DOM fallbacks.
   * @param {Target} target
   * @param {boolean} create
   * @returns {Promise<FileSystemFileHandle | null>}
   */
  async openHandle({ entry, segments }, create) {
    if (!entry) return openFile(await getOpfsRoot(this.rt), segments, create);
    if (entry.kind === 'fsa-dir') return openFile(entry.handle, segments, create);
    return entry.kind === 'fsa-file' ? entry.handle : null;
  }

  /** @returns {Error} */
  readOnlyError() {
    return this.rt.fail(this.rt.Unsupported, 'files picked via <input type="file"> are read-only');
  }

  /**
   * Runs an operation with every failure converted to a `HostError`.
   * @template T
   * @param {() => Promise<T>} run
   * @returns {Promise<T>}
   */
  async guarded(run) {
    try {
      return await run();
    } catch (err) {
      throw toHostError(this.rt, err);
    }
  }

  /**
   * Runs a call that waits for the user, which `cancel(requestId)` and `dispose()` can settle early.
   * `run` starts synchronously, which keeps the caller's user gesture. A dismissed File System Access
   * picker rejects with `AbortError`, which resolves to `dismissed`.
   * @template T
   * @param {number} requestId
   * @param {T} dismissed
   * @param {(signal: AbortSignal) => Promise<T>} run
   * @returns {Promise<T>}
   */
  runPrompt(requestId, dismissed, run) {
    const ctl = new AbortController();
    const { signal } = ctl;
    this.pending.set(requestId, ctl);
    /** @type {Promise<never>} */
    const cancelled = new Promise((_, reject) => {
      signal.addEventListener('abort', () => {
        reject(this.rt.fail(this.rt.Cancelled, 'request cancelled'));
      });
    });
    return this.guarded(async () => {
      try {
        return await Promise.race([run(signal), cancelled]);
      } catch (err) {
        if (isAbortError(err)) return dismissed;
        throw err;
      } finally {
        this.pending.delete(requestId);
      }
    });
  }

  /** @returns {FilesystemCapabilities} */
  capabilities() {
    const fsa = fsaPickers();
    const hasDoc = getDocument() !== null;
    const hasOpfs = hasOpfsSupport();
    const pickFiles = fsa.showOpenFilePicker !== undefined || hasDoc;
    const pickDirectories = fsa.showDirectoryPicker !== undefined || hasDomDirectoryPicker();
    return {
      supportsAppStorage: hasOpfs,
      supportsUserDirs: false,
      supportsPickFiles: pickFiles,
      supportsPickDirectories: pickDirectories,
      supportsSaveInPlace: fsa.showSaveFilePicker !== undefined,
      supportsFileIo: hasOpfs || pickFiles || pickDirectories,
      supportsPersistableGrants: getIndexedDb() !== null && fsa.showOpenFilePicker !== undefined,
      supportsRawPaths: false,
    };
  }

  /**
   * @param {StandardPathKind} kind
   * @returns {string}
   */
  standardPath(kind) {
    const dir = OPFS_DIRS[kind];
    if (dir !== undefined && hasOpfsSupport()) return `${OPFS_PREFIX}${dir}`;
    if (dir !== undefined || kind === PATH_DOCUMENTS || kind === PATH_DOWNLOADS) {
      throw this.rt.fail(this.rt.Unsupported, 'this browser does not expose the requested directory');
    }
    throw this.rt.fail(this.rt.InvalidArg, `invalid StandardPathKind: ${String(kind)}`);
  }

  /**
   * @param {FilePickerOptions} opts
   * @param {number} requestId
   * @returns {Promise<Array<string>>}
   */
  pickFiles(opts, requestId) {
    return this.runPrompt(requestId, /** @type {Array<string>} */ ([]), async (signal) => {
      const fsa = fsaPickers();
      const startIn = resolveStartIn(opts.initialDir, this.entries);
      /** @type {Array<NvFileSystemHandle>} */
      let handles;
      if (opts.pickDirectories && fsa.showDirectoryPicker) {
        handles = [await fsa.showDirectoryPicker({ ...(startIn && { startIn }) })];
      } else if (!opts.pickDirectories && fsa.showOpenFilePicker) {
        const types = buildFsaTypes(opts.filters);
        handles = await fsa.showOpenFilePicker({
          multiple: opts.allowMultiple,
          ...(types && { types }),
          ...(startIn && { startIn }),
        });
      } else {
        const files = await pickViaDomInput(this.rt, opts, signal);
        if (signal.aborted || files.length === 0) return [];
        if (opts.pickDirectories) return [this.registerDomDirectory(files)];
        return files.map((file) =>
          this.register(file.name, (name, baseUri) => ({ kind: 'dom-file', file, name, baseUri })),
        );
      }
      return signal.aborted ? [] : handles.map((handle) => this.registerHandle(handle));
    });
  }

  /**
   * @param {SaveFileOptions} opts
   * @param {number} requestId
   * @returns {Promise<string | null>}
   */
  saveFile(opts, requestId) {
    return this.runPrompt(requestId, /** @type {string | null} */ (null), async (signal) => {
      const { showSaveFilePicker } = fsaPickers();
      if (!showSaveFilePicker) {
        if (!getDocument()) throw this.rt.fail(this.rt.Unsupported, 'browser downloads are unavailable');
        requireUserGesture(this.rt);
        return this.register(
          opts.defaultName ?? '',
          (name, baseUri) => ({ kind: 'download', name, baseUri }),
          NV_DOWNLOAD_PREFIX,
        );
      }
      const types = buildFsaTypes(opts.filters);
      const startIn = resolveStartIn(opts.initialDir, this.entries);
      const suggestedName = sanitizeFileName(opts.defaultName, '');
      const handle = await showSaveFilePicker.call(globalThis, {
        ...(suggestedName && { suggestedName }),
        ...(types && { types }),
        ...(startIn && { startIn }),
      });
      return signal.aborted ? null : this.registerHandle(handle);
    });
  }

  /**
   * @param {string} uri
   * @param {number} _requestId
   * @returns {Promise<Uint8Array>}
   */
  readFile(uri, _requestId) {
    return this.guarded(async () => {
      const target = this.resolveFile(uri);
      const { entry, segments } = target;
      if (entry?.kind === 'download') {
        throw this.rt.fail(this.rt.Unsupported, 'a download URI cannot be read');
      }
      if (entry?.kind === 'dom-file') return readBlob(entry.file);
      if (entry?.kind === 'dom-dir') {
        const path = segments.join('/');
        const file = entry.files.get(path);
        if (file) return readBlob(file);
        // The path names a directory, or uses a file as one.
        const isDir = Array.from(entry.files.keys()).some(
          (p) => p.startsWith(`${path}/`) || path.startsWith(`${p}/`),
        );
        throw this.rt.fail(isDir ? this.rt.IoError : this.rt.NotFound, `no such file: ${uri}`);
      }
      const handle = await this.openHandle(target, false);
      return readBlob(await /** @type {FileSystemFileHandle} */ (handle).getFile());
    });
  }

  /**
   * @param {string} uri
   * @param {Uint8Array} data
   * @param {number} _requestId
   * @returns {Promise<void>}
   */
  writeFile(uri, data, _requestId) {
    return this.guarded(async () => {
      const target = this.resolveFile(uri);
      if (target.entry?.kind === 'download') {
        triggerBrowserDownload(this.rt, target.entry.name, data);
        return;
      }
      const handle = await this.openHandle(target, true);
      if (!handle) throw this.readOnlyError();
      await writeHandle(handle, data);
    });
  }

  /**
   * @param {string} uri
   * @param {number} _requestId
   * @returns {Promise<void>}
   */
  deleteFile(uri, _requestId) {
    return this.guarded(async () => {
      const { entry, id, segments } = this.resolveFile(uri);
      if (!entry) return removeFile(await getOpfsRoot(this.rt), segments);
      if (entry.kind === 'fsa-dir') return removeFile(entry.handle, segments);
      if (entry.kind === 'dom-file' || entry.kind === 'dom-dir') throw this.readOnlyError();
      if (entry.kind === 'download' || !entry.handle.remove) {
        throw this.rt.fail(this.rt.Unsupported, 'this browser cannot delete the picked file');
      }
      await entry.handle.remove();
      this.entries.delete(id);
      for (const [token, uri] of this.resolvedGrants) {
        if (uri === entry.baseUri) this.resolvedGrants.delete(token);
      }
    });
  }

  /**
   * @param {string} uri
   * @param {AccessMode} mode
   * @param {number} _requestId
   * @returns {Promise<string>}
   */
  persistGrant(uri, mode, _requestId) {
    return this.guarded(async () => {
      accessModeToPermission(this.rt, mode);
      const { entry, segments } = this.resolve(uri);
      if (!entry) return this.opfsUri(segments);
      if (entry.kind !== 'fsa-file' && entry.kind !== 'fsa-dir') {
        throw this.rt.fail(this.rt.Unsupported, 'this browser cannot keep access to the picked entry');
      }
      if ((await handlePermission(this.rt, entry.handle, mode, 'queryPermission')) === GRANT_DENIED) {
        throw this.rt.fail(this.rt.PermissionDenied, `access denied: ${uri}`);
      }
      return this.grantStore.put({ handle: entry.handle, subpath: encodePath(segments) });
    });
  }

  /**
   * @param {string} token
   * @param {number} _requestId
   * @returns {Promise<string>}
   */
  resolveGrant(token, _requestId) {
    return this.guarded(async () => {
      if (token.startsWith(OPFS_PREFIX)) return this.opfsUri(this.resolve(token).segments);
      const { handle, subpath } = await this.grantStore.get(token);
      let baseUri = this.resolvedGrants.get(token);
      if (!baseUri) {
        baseUri = this.registerHandle(handle);
        this.resolvedGrants.set(token, baseUri);
      }
      return subpath ? `${baseUri}/${subpath}` : baseUri;
    });
  }

  /**
   * Private storage needs no grant, so its URIs serve as their own grant tokens.
   * @param {Array<string>} segments
   * @returns {string}
   */
  opfsUri(segments) {
    if (!hasOpfsSupport()) throw this.rt.fail(this.rt.Unsupported, 'writable OPFS is unavailable');
    return `${OPFS_PREFIX}${encodePath(segments)}`;
  }

  /**
   * @param {string} uri
   * @param {AccessMode} mode
   * @param {'queryPermission' | 'requestPermission'} method
   * @returns {Promise<GrantState>}
   */
  async grantState(uri, mode, method) {
    accessModeToPermission(this.rt, mode);
    const { entry } = this.resolve(uri);
    if (!entry) return hasOpfsSupport() ? GRANT_GRANTED : GRANT_UNSUPPORTED;
    if (entry.kind === 'fsa-file' || entry.kind === 'fsa-dir') {
      return handlePermission(this.rt, entry.handle, mode, method);
    }
    const readable = entry.kind !== 'download' && mode === ACCESS_READ;
    return readable ? GRANT_GRANTED : GRANT_UNSUPPORTED;
  }

  /**
   * @param {string} uri
   * @param {AccessMode} mode
   * @param {number} _requestId
   * @returns {Promise<GrantState>}
   */
  checkGrant(uri, mode, _requestId) {
    return this.guarded(() => this.grantState(uri, mode, 'queryPermission'));
  }

  /**
   * @param {string} uri
   * @param {AccessMode} mode
   * @param {number} requestId
   * @returns {Promise<GrantState>}
   */
  requestGrant(uri, mode, requestId) {
    return this.runPrompt(requestId, GRANT_PROMPT, () => this.grantState(uri, mode, 'requestPermission'));
  }

  /**
   * @param {string} token
   * @param {number} _requestId
   * @returns {Promise<void>}
   */
  releaseGrant(token, _requestId) {
    return this.guarded(async () => {
      if (token.startsWith(OPFS_PREFIX)) {
        this.resolve(token);
        return;
      }
      await this.grantStore.delete(token);
      this.resolvedGrants.delete(token);
    });
  }

  /** @param {number} requestId */
  cancel(requestId) {
    this.pending.get(requestId)?.abort();
  }

  dispose() {
    for (const ctl of this.pending.values()) ctl.abort();
    this.entries.clear();
    this.resolvedGrants.clear();
    this.grantStore.close();
  }
}

/** @type {import('../ts/filesystem_hybrid.generated.js').CreateFilesystemHost} */
export const createFilesystemHost = (_events, rt) => new WebFilesystemHost(rt);
