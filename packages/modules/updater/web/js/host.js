// @ts-check
import { NvUpdaterPolicy } from './nv_updater_policy.generated.js';

/**
 * Browser / PWA updater leaf (`packages/modules/updater/web/js/host.js`).
 *
 * Drives Service Worker `registration.update()`, `updatefound` / `waiting` detection,
 * `{ type: 'NV_SKIP_WAITING' }` activation + single-reload `controllerchange` handling,
 * `sw-manifest.json` ETag polling, and asset-only live refresh via `setWebAssetManifest`.
 */

/**
 * @typedef {object} SwManifest
 * @property {number} [schema_version]
 * @property {string} version
 * @property {string} [revision]
 * @property {string} [cache_name]
 * @property {string} [strategy]
 * @property {string} [wasm_hash]
 * @property {string} [sw_hash]
 * @property {string} [assets_hash]
 * @property {string} [assets_manifest_url]
 * @property {string[]} [precache]
 */

/**
 * @typedef {object} WebUpdaterOptions
 * @property {string} [manifestUrl]
 * @property {string} [baseOrigin]
 * @property {number} [maxAssetBytes]
 * @property {typeof fetch} [fetchFn]
 * @property {{ serviceWorker?: ServiceWorkerContainer }} [navigatorObj]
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
    this.fetchFn = options.fetchFn ?? (typeof fetch === 'function' ? fetch.bind(globalThis) : null);
    this.navigatorObj = options.navigatorObj ?? (typeof navigator !== 'undefined' ? navigator : null);
    this.onReload = options.onReload ?? (() => {
      if (typeof window !== 'undefined' && window.location) window.location.reload();
    });
    this.setWebAssetManifest = options.setWebAssetManifest ?? null;
    this.onStateChange = options.onStateChange ?? null;

    /** @type {ServiceWorkerRegistration | null} */
    this.registration = null;
    /** @type {string | null} */
    this.etag = null;
    /** @type {SwManifest | null} */
    this.currentManifest = null;
    this.updateWaiting = false;
    this._reloading = false;
    this._controllerListener = null;
    this._updateFoundListener = null;
    /** @type {ServiceWorkerRegistration | null} */
    this._attachedRegistration = null;
  }

  /** Attaches idempotently to a Service Worker registration and observes `updatefound` / `waiting`. */
  async attach(registration = null) {
    const sw = this.navigatorObj?.serviceWorker;
    const reg = registration ?? (sw ? (await sw.getRegistration()) ?? null : null);
    if (!reg) {
      this.registration = null;
      return false;
    }

    if (this._attachedRegistration && this._attachedRegistration !== reg && this._updateFoundListener) {
      this._attachedRegistration.removeEventListener('updatefound', this._updateFoundListener);
      this._updateFoundListener = null;
      this._attachedRegistration = null;
    }

    this.registration = reg;
    if (reg.waiting && !this.updateWaiting) {
      this._markWaiting();
    }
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

  /** Triggers `registration.update()` and polls `sw-manifest.json` with ETag revalidation. */
  async checkForUpdate() {
    if (!this.registration) await this.attach();
    if (this.registration && typeof this.registration.update === 'function') {
      await this.registration.update();
    }
    const manifestResult = await this.pollManifest();
    return {
      waiting: this.updateWaiting || Boolean(this.registration?.waiting),
      ...manifestResult,
    };
  }

  /**
   * Polls `sw-manifest.json` using `If-None-Match` ETag headers.
   * Supports unified schema fields (`schema_version`, `version`, `revision`, `cache_name`,
   * `strategy`, `wasm_hash`, `sw_hash`, `assets_hash`, `assets_manifest_url`, `precache`),
   * falling back to `revision` when `wasm_hash` is absent.
   */
  async pollManifest() {
    if (!this.fetchFn) return { changed: false, assetOnly: false, manifest: this.currentManifest };
    /** @type {Record<string, string>} */
    const headers = {};
    if (this.etag) headers['If-None-Match'] = this.etag;
    const resp = await this.fetchFn(this.manifestUrl, { headers, cache: 'no-cache' });
    if (resp.status === 304) {
      return { changed: false, assetOnly: false, manifest: this.currentManifest };
    }
    if (!resp.ok) {
      throw new Error(`sw-manifest fetch failed (${resp.status})`);
    }
    const nextEtag = resp.headers?.get?.('etag') ?? resp.headers?.get?.('ETag') ?? null;
    /** @type {SwManifest} */
    const next = await resp.json();
    const prev = this.currentManifest;
    this.etag = nextEtag;
    this.currentManifest = next;

    if (!prev) {
      return { changed: false, assetOnly: false, manifest: next };
    }

    const prevCodeHash = prev.wasm_hash ?? prev.revision ?? null;
    const nextCodeHash = next.wasm_hash ?? next.revision ?? null;
    const codeChanged = prevCodeHash !== nextCodeHash || prev.sw_hash !== next.sw_hash;
    const assetsChanged =
      prev.assets_hash !== next.assets_hash || prev.assets_manifest_url !== next.assets_manifest_url;

    if (!codeChanged && assetsChanged) {
      await this._refreshAssetsLive(next);
      this.onStateChange?.({ kind: 'assets_refreshed', waiting: false, manifest: next, assetOnly: true });
      return { changed: true, assetOnly: true, manifest: next };
    }

    const changed = codeChanged || prev.version !== next.version;
    if (changed) {
      this.onStateChange?.({ kind: 'manifest_changed', waiting: this.updateWaiting, manifest: next, assetOnly: false });
    }
    return { changed, assetOnly: false, manifest: next };
  }

  /** Posts `{ type: 'NV_SKIP_WAITING' }` to the waiting Service Worker to trigger activation. */
  applyUpdate() {
    const waiting = this.registration?.waiting;
    if (!waiting) return false;
    waiting.postMessage(NV_SKIP_WAITING_MESSAGE);
    this.onStateChange?.({ kind: 'applying', waiting: true });
    return true;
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
    try {
      parsed = new URL(rawUrl, this.baseOrigin);
    } catch {
      throw new Error(`invalid asset manifest URL: ${rawUrl}`);
    }
    const sameOriginHttp =
      parsed.origin === this.baseOrigin && (parsed.protocol === 'http:' || parsed.protocol === 'https:');
    if (parsed.protocol !== 'https:' && !sameOriginHttp) {
      throw new Error(`disallowed asset manifest URL: ${rawUrl}`);
    }
  }

  /** @param {SwManifest} manifest */
  async _refreshAssetsLive(manifest) {
    if (!manifest.assets_manifest_url || !this.fetchFn || !this.setWebAssetManifest) return;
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
      if (actualHex !== expectedHex) {
        throw new Error(`asset manifest SHA-256 mismatch: expected ${expectedHex}, got ${actualHex}`);
      }
    }
    await this.setWebAssetManifest(bytes, manifest);
  }
}

/** @param {WebUpdaterOptions} [options] */
export function createUpdaterWebHost(options) {
  return new WebUpdaterHost(options);
}
