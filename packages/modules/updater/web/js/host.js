// @ts-check
import { NvUpdaterPolicy } from './nv_updater_policy.generated.js';

/**
 * Browser / PWA updater leaf (`packages/modules/updater/web/js/host.js`).
 *
 * Drives Service Worker `registration.update()`, `updatefound` / `waiting` detection,
 * `{ type: 'NV_SKIP_WAITING' }` activation + single-reload `controllerchange` handling,
 * `sw-manifest.json` ETag polling (committing ETag/manifest strictly after asset install
 * succeeds), and asset-only live refresh via an explicit `setWebAssetManifest` callback.
 */

/**
 * @typedef {object} SwManifest
 * @property {number} [schema_version]
 * @property {string} version
 * @property {string} [revision]
 * @property {string} [code_revision]
 * @property {string} [cache_name]
 * @property {string} [strategy]
 * @property {string} [wasm_hash]
 * @property {string} [js_hash]
 * @property {string} [html_hash]
 * @property {string} [sw_hash]
 * @property {string} [assets_hash]
 * @property {string} [assets_manifest_url]
 * @property {string[]} [precache]
 */

/**
 * @typedef {object} WebUpdateResult
 * @property {boolean} available
 * @property {'none' | 'service_worker' | 'wasm' | 'assets_only' | 'manifest'} kind
 * @property {string | null} version
 * @property {string | null} revision
 * @property {boolean} assetsOnly
 * @property {boolean} applied
 * @property {boolean} [waiting]
 * @property {boolean} [changed]
 * @property {boolean} [assetOnly]
 * @property {SwManifest | null} [manifest]
 */

/**
 * @typedef {object} WebUpdaterOptions
 * @property {string} [manifestUrl]
 * @property {string} [baseOrigin]
 * @property {number} [maxAssetBytes]
 * @property {typeof fetch | null} [fetchFn]
 * @property {{ serviceWorker?: ServiceWorkerContainer } | null} [navigatorObj]
 * @property {() => void} [onReload]
 * @property {(bytes: Uint8Array, manifest: SwManifest) => Promise<void> | void} [setWebAssetManifest]
 * @property {(event: { kind: string, waiting?: boolean, manifest?: SwManifest, assetOnly?: boolean }) => void} [onStateChange]
 */

export const NV_SKIP_WAITING_MESSAGE = Object.freeze({ type: 'NV_SKIP_WAITING' });
export const MAX_OTA_ASSET_BYTES = NvUpdaterPolicy.maxOtaAssetBytes;
export const UPDATER_LIMITS = Object.freeze({
  maxManifestBytes: NvUpdaterPolicy.maxManifestBytes,
  maxWasmBytes: NvUpdaterPolicy.maxWasmBytes,
  maxOtaAssetBytes: NvUpdaterPolicy.maxOtaAssetBytes,
  maxStateFileBytes: NvUpdaterPolicy.maxStateFileBytes,
  maxBootAttempts: NvUpdaterPolicy.maxBootAttempts,
  maxBlacklistEntries: NvUpdaterPolicy.maxBlacklistEntries,
  progressMinIntervalMs: NvUpdaterPolicy.progressMinIntervalMs,
  progressMinBytesDelta: NvUpdaterPolicy.progressMinBytesDelta,
  defaultHealthWatchdogMs: NvUpdaterPolicy.defaultHealthWatchdogMs,
  minCheckIntervalMs: NvUpdaterPolicy.minCheckIntervalMs,
});

export class WebUpdaterHost {
  /** @param {WebUpdaterOptions} [options] */
  constructor(options = {}) {
    this.manifestUrl = options.manifestUrl ?? '/sw-manifest.json';
    this.baseOrigin =
      options.baseOrigin ??
      (typeof location !== 'undefined' && location?.origin && location.origin !== 'null'
        ? location.origin
        : 'https://localhost');
    this.maxAssetBytes = options.maxAssetBytes ?? MAX_OTA_ASSET_BYTES;
    this.fetchFn = options.fetchFn === undefined ? (typeof fetch === 'function' ? fetch.bind(globalThis) : null) : options.fetchFn;
    this.navigatorObj = options.navigatorObj === undefined ? (typeof navigator !== 'undefined' ? navigator : null) : options.navigatorObj;
    this.onReload = options.onReload ?? (() => { if (typeof window !== 'undefined' && window.location) window.location.reload(); });
    this.setWebAssetManifest = options.setWebAssetManifest ?? null;
    this.onStateChange = options.onStateChange ?? null;

    /** @type {ServiceWorkerRegistration | null} */
    this.registration = null;
    /** @type {string | null} */
    this._lastEtag = null;
    /** @type {SwManifest | null} */
    this._lastManifest = null;
    this.updateWaiting = false;
    this._reloading = false;
    this._controllerListener = null;
    this._updateFoundListener = null;
    /** @type {ServiceWorkerRegistration | null} */
    this._attachedRegistration = null;
  }

  get etag() { return this._lastEtag; }
  set etag(v) { this._lastEtag = v; }
  get currentManifest() { return this._lastManifest; }
  set currentManifest(v) { this._lastManifest = v; }

  /** Attaches idempotently to a Service Worker registration and observes `updatefound` / `waiting`. */
  async attach(registration = null) {
    const sw = this.navigatorObj?.serviceWorker;
    const reg = registration ?? (sw ? (await sw.getRegistration()) ?? null : null);
    if (!reg) { this.registration = null; return false; }

    if (this._attachedRegistration && this._attachedRegistration !== reg && this._updateFoundListener) {
      this._attachedRegistration.removeEventListener('updatefound', this._updateFoundListener);
      this._updateFoundListener = null;
      this._attachedRegistration = null;
    }

    this.registration = reg;
    if (reg.waiting && !this.updateWaiting) this._markWaiting();
    if (!this._updateFoundListener) {
      this._updateFoundListener = () => {
        const installing = this.registration?.installing;
        if (!installing) return;
        const onStateChange = () => {
          if (installing.state === 'installed' && this.navigatorObj?.serviceWorker?.controller) {
            installing.removeEventListener('statechange', onStateChange);
            this._markWaiting();
          }
        };
        installing.addEventListener('statechange', onStateChange);
      };
      reg.addEventListener('updatefound', this._updateFoundListener);
      this._attachedRegistration = reg;
    }

    if (sw && !this._controllerListener) {
      this._controllerListener = () => {
        if (this._reloading) return;
        this._reloading = true;
        this.onReload();
      };
      sw.addEventListener('controllerchange', this._controllerListener);
    }
    return true;
  }

  /** Triggers `registration.update()` and polls `sw-manifest.json`, returning a structured result. */
  async check() {
    if (!this.registration) await this.attach();
    if (this.registration && typeof this.registration.update === 'function') await this.registration.update();
    const manifestResult = await this.pollManifest();
    const waiting = this.updateWaiting || Boolean(this.registration?.waiting);
    const available = waiting || manifestResult.available;
    /** @type {WebUpdateResult['kind']} */
    const kind = manifestResult.assetsOnly ? 'assets_only' : (waiting ? 'service_worker' : manifestResult.kind);
    return {
      available,
      kind,
      version: manifestResult.version,
      revision: manifestResult.revision,
      assetsOnly: manifestResult.assetsOnly,
      applied: manifestResult.applied,
      waiting,
      changed: manifestResult.changed,
      assetOnly: manifestResult.assetsOnly,
      manifest: manifestResult.manifest,
    };
  }

  /** Alias for `check()` preserving existing callers. */
  async checkForUpdate() { return this.check(); }

  /**
   * Polls `sw-manifest.json` using `If-None-Match` ETag headers.
   * Decouples `sw_hash`, `wasm_hash` (fallback `revision`), and `assets_hash`.
   * Commits `_lastManifest` and `_lastEtag` ONLY after asset-only refresh succeeds.
   * @returns {Promise<WebUpdateResult>}
   */
  async pollManifest() {
    const noChange = (m = this._lastManifest) => ({
      available: false, changed: false, kind: /** @type {const} */ ('none'),
      version: m?.version ?? null, revision: m?.revision ?? null,
      assetsOnly: false, assetOnly: false, applied: false, manifest: m,
    });
    if (!this.fetchFn) return noChange();
    /** @type {Record<string, string>} */
    const headers = {};
    if (this._lastEtag) headers['If-None-Match'] = this._lastEtag;
    const resp = await this.fetchFn(this.manifestUrl, { headers, cache: 'no-cache' });
    if (resp.status === 304) return noChange();
    if (!resp.ok) throw new Error(`sw-manifest fetch failed (${resp.status})`);

    const nextEtag = resp.headers?.get?.('etag') ?? resp.headers?.get?.('ETag') ?? null;
    /** @type {SwManifest} */
    const next = await resp.json();
    const prev = this._lastManifest;
    if (!prev) {
      this._lastEtag = nextEtag;
      this._lastManifest = next;
      return noChange(next);
    }

    const swChanged = (prev.sw_hash ?? null) !== (next.sw_hash ?? null);
    const hasCodeRev = prev.code_revision !== undefined || next.code_revision !== undefined;
    const codeRevChanged = hasCodeRev && (prev.code_revision ?? null) !== (next.code_revision ?? null);
    const wasmChanged = hasCodeRev
      ? (prev.wasm_hash ?? null) !== (next.wasm_hash ?? null)
      : (prev.wasm_hash ?? prev.revision ?? null) !== (next.wasm_hash ?? next.revision ?? null);
    const jsOrHtmlChanged = (prev.js_hash ?? null) !== (next.js_hash ?? null) || (prev.html_hash ?? null) !== (next.html_hash ?? null);
    const assetsChanged = prev.assets_hash !== next.assets_hash || prev.assets_manifest_url !== next.assets_manifest_url;
    const codeChanged = codeRevChanged || swChanged || wasmChanged || jsOrHtmlChanged;

    if (!codeChanged && assetsChanged) {
      // Commit `_lastEtag` / `_lastManifest` ONLY after `_refreshAssetsLive` succeeds so failures retry.
      await this._refreshAssetsLive(next);
      this._lastEtag = nextEtag;
      this._lastManifest = next;
      this.onStateChange?.({ kind: 'assets_refreshed', waiting: false, manifest: next, assetOnly: true });
      return {
        available: true, changed: true, kind: 'assets_only',
        version: next.version ?? null, revision: next.revision ?? null,
        assetsOnly: true, assetOnly: true, applied: true, manifest: next,
      };
    }

    this._lastEtag = nextEtag;
    this._lastManifest = next;
    const changed = codeChanged || prev.version !== next.version;
    /** @type {WebUpdateResult['kind']} */
    const kind = (swChanged || codeRevChanged || jsOrHtmlChanged) ? 'service_worker' : (wasmChanged ? 'wasm' : (changed ? 'manifest' : 'none'));
    if (changed) this.onStateChange?.({ kind: 'manifest_changed', waiting: this.updateWaiting, manifest: next, assetOnly: false });
    return {
      available: changed, changed, kind,
      version: next.version ?? null, revision: next.revision ?? null,
      assetsOnly: false, assetOnly: false, applied: false, manifest: next,
    };
  }

  /** Posts `{ type: 'NV_SKIP_WAITING' }` to the waiting Service Worker to trigger activation. */
  applyUpdate() {
    const waiting = this.registration?.waiting;
    if (!waiting) return false;
    waiting.postMessage(NV_SKIP_WAITING_MESSAGE);
    this.onStateChange?.({ kind: 'applying', waiting: true });
    return true;
  }

  /** Applies any waiting Service Worker update and returns a structured result. @returns {Promise<WebUpdateResult>} */
  async apply() {
    const m = this._lastManifest;
    const applied = this.applyUpdate();
    return {
      available: applied,
      kind: applied ? 'service_worker' : 'none',
      version: m?.version ?? null,
      revision: m?.revision ?? null,
      assetsOnly: false,
      applied,
    };
  }

  /** Detaches `updatefound` and `controllerchange` listeners. */
  dispose() {
    if (this._attachedRegistration && this._updateFoundListener) {
      this._attachedRegistration.removeEventListener('updatefound', this._updateFoundListener);
      this._updateFoundListener = null;
      this._attachedRegistration = null;
    }
    const sw = this.navigatorObj?.serviceWorker;
    if (sw && this._controllerListener) {
      sw.removeEventListener('controllerchange', this._controllerListener);
      this._controllerListener = null;
    }
  }

  _markWaiting() {
    this.updateWaiting = true;
    this.onStateChange?.({ kind: 'waiting', waiting: true });
  }

  /** @param {string} rawUrl */
  _validateAssetUrl(rawUrl) {
    let parsed;
    try { parsed = new URL(rawUrl, this.baseOrigin); } catch { throw new Error(`invalid asset manifest URL: ${rawUrl}`); }
    const sameOriginHttp = parsed.origin === this.baseOrigin && (parsed.protocol === 'http:' || parsed.protocol === 'https:');
    if (parsed.protocol !== 'https:' && !sameOriginHttp) throw new Error(`disallowed asset manifest URL: ${rawUrl}`);
  }

  /** @param {SwManifest} manifest */
  async _refreshAssetsLive(manifest) {
    if (typeof this.setWebAssetManifest !== 'function') {
      throw new Error('setWebAssetManifest callback is required for asset-only live refresh');
    }
    if (!this.fetchFn) throw new Error('fetchFn is required for asset-only live refresh');
    if (!manifest.assets_manifest_url) throw new Error('assets_manifest_url is required for asset-only live refresh');
    this._validateAssetUrl(manifest.assets_manifest_url);
    const resp = await this.fetchFn(manifest.assets_manifest_url, { cache: 'no-cache' });
    if (!resp.ok) throw new Error(`asset manifest fetch failed (${resp.status})`);
    const contentLength = resp.headers?.get?.('content-length') ?? resp.headers?.get?.('Content-Length');
    if (contentLength != null && Number(contentLength) > this.maxAssetBytes) {
      throw new Error(`asset manifest size ${contentLength} exceeds max ${this.maxAssetBytes}`);
    }
    const bytes = new Uint8Array(await resp.arrayBuffer());
    if (bytes.byteLength > this.maxAssetBytes) {
      throw new Error(`asset manifest size ${bytes.byteLength} exceeds max ${this.maxAssetBytes}`);
    }
    if (manifest.assets_hash) {
      const subtle = globalThis.crypto?.subtle;
      if (!subtle) throw new Error('WebCrypto subtle.digest unavailable for assets_hash verification');
      const digestBuf = await subtle.digest('SHA-256', bytes);
      const actualHex = Array.from(new Uint8Array(digestBuf), (b) => b.toString(16).padStart(2, '0')).join('');
      const expectedHex = manifest.assets_hash.trim().toLowerCase().replace(/^sha256:/, '');
      if (actualHex !== expectedHex) throw new Error(`asset manifest SHA-256 mismatch: expected ${expectedHex}, got ${actualHex}`);
    }
    await this.setWebAssetManifest(bytes, manifest);
  }
}

/** @param {WebUpdaterOptions} [options] */
export function createUpdaterWebHost(options) {
  return new WebUpdaterHost(options);
}
