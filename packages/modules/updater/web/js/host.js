// @ts-check
/**
 * Browser / PWA updater leaf (`packages/modules/updater/web/js/host.js`).
 *
 * Drives Service Worker `registration.update()`, `updatefound` / `waiting` detection,
 * `{ type: 'NV_SKIP_WAITING' }` activation + single-reload `controllerchange` handling,
 * `sw-manifest.json` ETag polling, and asset-only live refresh via `setWebAssetManifest`.
 */

/**
 * @typedef {object} SwManifest
 * @property {string} version
 * @property {string} [wasm_hash]
 * @property {string} [sw_hash]
 * @property {string} [assets_hash]
 * @property {string} [assets_manifest_url]
 */

/**
 * @typedef {object} WebUpdaterOptions
 * @property {string} [manifestUrl]
 * @property {typeof fetch} [fetchFn]
 * @property {{ serviceWorker?: ServiceWorkerContainer }} [navigatorObj]
 * @property {() => void} [onReload]
 * @property {(bytes: Uint8Array, manifest: SwManifest) => Promise<void> | void} [setWebAssetManifest]
 * @property {(event: { kind: string, waiting?: boolean, manifest?: SwManifest, assetOnly?: boolean }) => void} [onStateChange]
 */

export const NV_SKIP_WAITING_MESSAGE = Object.freeze({ type: 'NV_SKIP_WAITING' });

export class WebUpdaterHost {
  /** @param {WebUpdaterOptions} [options] */
  constructor(options = {}) {
    this.manifestUrl = options.manifestUrl ?? '/sw-manifest.json';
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
  }

  /** Attaches to an existing Service Worker registration and observes `updatefound` / `waiting`. */
  async attach(registration = null) {
    const sw = this.navigatorObj?.serviceWorker;
    this.registration = registration ?? (sw ? (await sw.getRegistration()) ?? null : null);
    if (!this.registration) return false;

    if (this.registration.waiting) {
      this._markWaiting();
    }
    this.registration.addEventListener('updatefound', () => {
      const installing = this.registration?.installing;
      if (!installing) return;
      installing.addEventListener('statechange', () => {
        if (installing.state === 'installed' && this.navigatorObj?.serviceWorker?.controller) {
          this._markWaiting();
        }
      });
    });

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
   * When only `assets_hash` / `assets_manifest_url` changed, fetches the `NVAM0001` manifest and
   * calls `setWebAssetManifest` for live asset-only refresh without reloading the page.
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

    const codeChanged =
      prev.wasm_hash !== next.wasm_hash || prev.sw_hash !== next.sw_hash;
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

  /** Detaches `controllerchange` listener. */
  dispose() {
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

  /** @param {SwManifest} manifest */
  async _refreshAssetsLive(manifest) {
    if (!manifest.assets_manifest_url || !this.fetchFn || !this.setWebAssetManifest) return;
    const resp = await this.fetchFn(manifest.assets_manifest_url, { cache: 'no-cache' });
    if (!resp.ok) throw new Error(`asset manifest fetch failed (${resp.status})`);
    const bytes = new Uint8Array(await resp.arrayBuffer());
    await this.setWebAssetManifest(bytes, manifest);
  }
}

/** @param {WebUpdaterOptions} [options] */
export function createUpdaterWebHost(options) {
  return new WebUpdaterHost(options);
}
