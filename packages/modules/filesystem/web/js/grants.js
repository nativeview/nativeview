// @ts-check
/**
 * IndexedDB handle persistence and File System Access permission helpers for `js/host.js`.
 */

import { validateUri } from './opfs.js';

/** @typedef {import('../ts/filesystem_hybrid.generated.js').AccessMode} AccessMode */
/** @typedef {import('../ts/filesystem_hybrid.generated.js').GrantState} GrantState */
/** @typedef {import('@nativeview/host').HybridHostRuntime} HybridHostRuntime */
/** @typedef {import('./opfs.js').NvFileSystemHandle} NvFileSystemHandle */

export const GRANT_DB_NAME = 'nv_filesystem_grants';
export const GRANT_DB_VERSION = 1;
export const GRANT_STORE_NAME = 'grants';
export const GRANT_URI_PREFIX = 'nv-grant://';

export const ACCESS_READ = /** @type {AccessMode} */ (1);
export const ACCESS_READ_WRITE = /** @type {AccessMode} */ (2);

export const GRANT_GRANTED = /** @type {GrantState} */ (1);
export const GRANT_PROMPT = /** @type {GrantState} */ (2);
export const GRANT_DENIED = /** @type {GrantState} */ (3);
export const GRANT_UNSUPPORTED = /** @type {GrantState} */ (4);

/**
 * @typedef {{
 *   handle: NvFileSystemHandle,
 *   subpath: string,
 * }} PersistedGrantRecord
 */

/** @returns {IDBFactory | null} */
export function getIndexedDb() {
  const idb = /** @type {{ indexedDB?: IDBFactory | null }} */ (globalThis).indexedDB;
  return idb && typeof idb.open === 'function' ? idb : null;
}

/**
 * Maps `AccessMode` (`1` / `2`) to FSA permission mode string.
 * @param {HybridHostRuntime} rt
 * @param {AccessMode} mode
 * @returns {'read' | 'readwrite'}
 */
export function accessModeToPermission(rt, mode) {
  if (mode === ACCESS_READ) return 'read';
  if (mode === ACCESS_READ_WRITE) return 'readwrite';
  throw rt.fail(rt.InvalidArg, `invalid AccessMode discriminant: ${String(mode)}`);
}

/**
 * Maps FSA permission strings (`'granted' | 'prompt' | 'denied'`) to `GrantState`.
 * @param {string} state
 * @returns {GrantState}
 */
export function mapPermissionState(state) {
  switch (state) {
    case 'granted':
      return GRANT_GRANTED;
    case 'prompt':
      return GRANT_PROMPT;
    case 'denied':
      return GRANT_DENIED;
    default:
      return GRANT_UNSUPPORTED;
  }
}

/**
 * Queries (or, from a user gesture, requests) File System Access permission on a handle. Handles
 * without permission methods carry no permission state and are always granted.
 * @param {HybridHostRuntime} rt
 * @param {NvFileSystemHandle} handle
 * @param {AccessMode} mode
 * @param {'queryPermission' | 'requestPermission'} method
 * @returns {Promise<GrantState>}
 */
export async function handlePermission(rt, handle, mode, method) {
  const permMode = accessModeToPermission(rt, mode);
  if (typeof handle[method] !== 'function') return GRANT_GRANTED;
  return mapPermissionState(await handle[method]({ mode: permMode }));
}

/**
 * Extracts the grant key from an `nv-grant://<id>` token.
 * @param {HybridHostRuntime} rt
 * @param {string} token
 * @returns {string}
 */
export function parseGrantToken(rt, token) {
  validateUri(rt, token);
  if (!token.startsWith(GRANT_URI_PREFIX)) {
    throw rt.fail(rt.InvalidArg, 'invalid grant token scheme');
  }
  const id = token.slice(GRANT_URI_PREFIX.length);
  if (id.length === 0 || id.includes('/')) {
    throw rt.fail(rt.InvalidArg, 'invalid grant token id');
  }
  return id;
}

/** IndexedDB-backed store for persisted `FileSystemHandle` grants. */
export class GrantStore {
  /** @param {HybridHostRuntime} rt */
  constructor(rt) {
    this.rt = rt;
    /** @type {Promise<IDBDatabase> | null} */
    this.dbPromise = null;
  }

  /** @returns {Promise<IDBDatabase>} */
  open() {
    const idb = getIndexedDb();
    if (!idb) {
      return Promise.reject(this.rt.fail(this.rt.Unsupported, 'IndexedDB is unavailable for persistent grants'));
    }
    if (this.dbPromise) return this.dbPromise;
    // Reopen on the next call once the connection failed or was closed by the browser (cleared site
    // data) or by a newer page's schema upgrade.
    const forget = () => {
      if (this.dbPromise === promise) this.dbPromise = null;
    };
    /** @type {Promise<IDBDatabase>} */
    const promise = new Promise((resolve, reject) => {
      const req = idb.open(GRANT_DB_NAME, GRANT_DB_VERSION);
      req.onupgradeneeded = () => {
        req.result.createObjectStore(GRANT_STORE_NAME);
      };
      req.onsuccess = () => {
        const db = req.result;
        db.onclose = forget;
        db.onversionchange = () => {
          db.close();
          forget();
        };
        resolve(db);
      };
      req.onerror = () => reject(req.error);
    });
    this.dbPromise = promise;
    promise.catch(forget);
    return promise;
  }

  /**
   * Runs one request in its own transaction and resolves with its result once committed.
   * @template T
   * @param {IDBTransactionMode} mode
   * @param {(store: IDBObjectStore) => IDBRequest<T>} request
   * @returns {Promise<T>}
   */
  async transact(mode, request) {
    const tx = await this.begin(mode);
    return new Promise((resolve, reject) => {
      const req = request(tx.objectStore(GRANT_STORE_NAME));
      tx.oncomplete = () => resolve(req.result);
      // Fires for failed requests and for failed commits (quota).
      tx.onabort = () => reject(tx.error ?? new Error('IndexedDB transaction aborted'));
    });
  }

  /**
   * Starts a transaction, reopening the database once when the connection was closed without
   * notice (WebKit does this to background tabs).
   * @param {IDBTransactionMode} mode
   * @returns {Promise<IDBTransaction>}
   */
  async begin(mode) {
    const db = await this.open();
    try {
      return db.transaction(GRANT_STORE_NAME, mode);
    } catch {
      this.dbPromise = null;
      return (await this.open()).transaction(GRANT_STORE_NAME, mode);
    }
  }

  /**
   * Persists a handle record and returns its `nv-grant://<id>` token.
   * @param {PersistedGrantRecord} record
   * @returns {Promise<string>}
   */
  async put(record) {
    const id = crypto.randomUUID();
    await this.transact('readwrite', (store) => store.put(record, id));
    return `${GRANT_URI_PREFIX}${id}`;
  }

  /**
   * Loads a persisted handle record by token, throwing `NotFound` if absent.
   * @param {string} token
   * @returns {Promise<PersistedGrantRecord>}
   */
  async get(token) {
    const id = parseGrantToken(this.rt, token);
    const record = /** @type {PersistedGrantRecord | undefined} */ (
      await this.transact('readonly', (store) => store.get(id))
    );
    if (!record) throw this.rt.fail(this.rt.NotFound, `grant token not found: ${token}`);
    return record;
  }

  /**
   * Deletes a persisted grant token. Releasing an unknown token is a no-op, as on native leaves.
   * @param {string} token
   * @returns {Promise<void>}
   */
  async delete(token) {
    const id = parseGrantToken(this.rt, token);
    await this.transact('readwrite', (store) => store.delete(id));
  }

  close() {
    const pending = this.dbPromise;
    this.dbPromise = null;
    pending?.then((db) => db.close(), () => {});
  }
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
