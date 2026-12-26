import test from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import module from 'node:module';
import { createUpdaterWebHost, MAX_OTA_ASSET_BYTES, NV_SKIP_WAITING_MESSAGE } from './host.js';

module.registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === '@nativeview/host') {
      return { url: new URL('../../../../core/host-ts/src/index.ts', import.meta.url).href, shortCircuit: true };
    }
    return nextResolve(specifier, context);
  },
});

const { ApplyMode, InstallOrigin, UpdateKind, UpdatePhase, UpdaterManager } = await import('../../js/src/index.ts');

function sha256Hex(bytes) {
  return crypto.createHash('sha256').update(bytes).digest('hex');
}

class FakeEventTarget {
  constructor() {
    this._listeners = new Map();
  }
  addEventListener(type, fn) {
    const list = this._listeners.get(type) ?? [];
    list.push(fn);
    this._listeners.set(type, list);
  }
  removeEventListener(type, fn) {
    const list = this._listeners.get(type) ?? [];
    this._listeners.set(type, list.filter((x) => x !== fn));
  }
  dispatch(type) {
    for (const fn of [...(this._listeners.get(type) ?? [])]) fn();
  }
}

function makeFakeSwEnv() {
  const swContainer = new FakeEventTarget();
  swContainer.controller = { state: 'activated' };
  const registration = new FakeEventTarget();
  registration.waiting = null;
  registration.installing = null;
  registration.updateCalls = 0;
  registration.update = async () => {
    registration.updateCalls += 1;
  };
  swContainer.getRegistration = async () => registration;
  return { swContainer, registration };
}

test('detects updatefound -> installed -> waiting, posts NV_SKIP_WAITING, and reloads once on controllerchange', async () => {
  const { swContainer, registration } = makeFakeSwEnv();
  const events = [];
  let reloadCount = 0;

  const host = createUpdaterWebHost({
    navigatorObj: { serviceWorker: swContainer },
    fetchFn: null,
    onReload: () => {
      reloadCount += 1;
    },
    onStateChange: (ev) => events.push(ev),
  });

  assert.equal(await host.attach(), true);
  assert.equal(host.updateWaiting, false);

  const worker = new FakeEventTarget();
  worker.state = 'installing';
  worker.posted = [];
  worker.postMessage = (msg) => worker.posted.push(msg);

  registration.installing = worker;
  registration.dispatch('updatefound');

  worker.state = 'installed';
  registration.waiting = worker;
  worker.dispatch('statechange');

  assert.equal(host.updateWaiting, true);
  assert.equal(events.some((e) => e.kind === 'waiting'), true);

  assert.equal(host.applyUpdate(), true);
  assert.deepEqual(worker.posted, [NV_SKIP_WAITING_MESSAGE]);

  // Duplicate controllerchange must trigger at most one reload.
  swContainer.dispatch('controllerchange');
  swContainer.dispatch('controllerchange');
  assert.equal(reloadCount, 1);

  host.dispose();
});

test('polls sw-manifest.json with ETag (304 no-op, asset-only live refresh, code change)', async () => {
  const { swContainer } = makeFakeSwEnv();
  const requests = [];
  let responsePlan = [];
  let refreshedBytes = null;
  let reloadCount = 0;

  const fetchFn = async (url, init = {}) => {
    requests.push({ url, headers: init.headers ?? {} });
    const next = responsePlan.shift();
    if (!next) throw new Error(`unexpected fetch to ${url}`);
    return next;
  };

  const makeResp = (status, body, etag) => ({
    status,
    ok: status >= 200 && status < 300,
    headers: { get: (k) => (k.toLowerCase() === 'etag' ? etag : null) },
    json: async () => body,
    arrayBuffer: async () => body.buffer,
  });

  const host = createUpdaterWebHost({
    manifestUrl: '/sw-manifest.json',
    navigatorObj: { serviceWorker: swContainer },
    fetchFn,
    onReload: () => {
      reloadCount += 1;
    },
    setWebAssetManifest: async (bytes) => {
      refreshedBytes = bytes;
    },
  });

  // 1. Initial baseline manifest fetch.
  responsePlan.push(
    makeResp(
      200,
      {
        version: '1.0.0',
        wasm_hash: 'aaa',
        sw_hash: 'sw1',
        assets_hash: 'asset1',
        assets_manifest_url: '/assets-v1.nvmanifest',
      },
      '"etag-1"',
    ),
  );
  const first = await host.checkForUpdate();
  assert.equal(first.changed, false);
  assert.equal(host.etag, '"etag-1"');

  // 2. Subsequent poll sends If-None-Match and handles 304 cleanly.
  responsePlan.push(makeResp(304, null, '"etag-1"'));
  const second = await host.pollManifest();
  assert.equal(second.changed, false);
  assert.equal(requests[1].headers['If-None-Match'], '"etag-1"');

  // 3. Asset-only change refreshes NVAM0001 live without reloading the page (SHA-256 verified).
  const nvamPayload = new Uint8Array([0x4e, 0x56, 0x41, 0x4d, 0x30, 0x30, 0x30, 0x31]);
  const nvamHash = sha256Hex(nvamPayload);
  responsePlan.push(
    makeResp(
      200,
      {
        schema_version: 1,
        version: '1.0.1',
        revision: 'rev-1',
        cache_name: 'nv-cache-v1',
        strategy: 'stale-while-revalidate',
        wasm_hash: 'aaa',
        sw_hash: 'sw1',
        assets_hash: nvamHash,
        assets_manifest_url: '/assets-v2.nvmanifest',
        precache: ['/index.html', '/app.wasm'],
      },
      '"etag-2"',
    ),
    makeResp(200, nvamPayload, null),
  );
  const third = await host.pollManifest();
  assert.equal(third.changed, true);
  assert.equal(third.assetOnly, true);
  assert.deepEqual(refreshedBytes, nvamPayload);
  assert.equal(reloadCount, 0);

  // 4. WASM hash change reports non-asset-only code update.
  responsePlan.push(
    makeResp(
      200,
      {
        version: '1.1.0',
        wasm_hash: 'bbb',
        sw_hash: 'sw2',
        assets_hash: nvamHash,
        assets_manifest_url: '/assets-v2.nvmanifest',
      },
      '"etag-3"',
    ),
  );
  const fourth = await host.pollManifest();
  assert.equal(fourth.changed, true);
  assert.equal(fourth.assetOnly, false);

  host.dispose();
});

test('unified sw-manifest.json falls back to revision when wasm_hash is absent', async () => {
  const { swContainer } = makeFakeSwEnv();
  const responses = [
    {
      status: 200,
      ok: true,
      headers: { get: () => '"r1"' },
      json: async () => ({
        schema_version: 1,
        version: '1.0.0',
        revision: 'rev-aaa',
        cache_name: 'nv-app-1',
        strategy: 'network-first',
        sw_hash: 'sw1',
        precache: ['/app.wasm'],
      }),
    },
    {
      status: 200,
      ok: true,
      headers: { get: () => '"r2"' },
      json: async () => ({
        schema_version: 1,
        version: '1.0.0',
        revision: 'rev-bbb',
        cache_name: 'nv-app-2',
        strategy: 'network-first',
        sw_hash: 'sw1',
        precache: ['/app.wasm'],
      }),
    },
  ];
  const host = createUpdaterWebHost({
    navigatorObj: { serviceWorker: swContainer },
    fetchFn: async () => responses.shift(),
    onReload: () => {},
  });
  const first = await host.pollManifest();
  assert.equal(first.changed, false);
  const second = await host.pollManifest();
  assert.equal(second.changed, true);
  assert.equal(second.assetOnly, false);
  host.dispose();
});

test('enforces asset URL validation, size bound, SHA-256 integrity, and idempotent attach/dispose', async () => {
  const { swContainer, registration } = makeFakeSwEnv();
  const payload = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);
  let appliedCount = 0;

  assert.equal(MAX_OTA_ASSET_BYTES, 64 * 1024 * 1024);

  // Idempotent attach does not register duplicate updatefound listeners; dispose removes them.
  const waitingEvents = [];
  const host = createUpdaterWebHost({
    baseOrigin: 'https://app.example.com',
    maxAssetBytes: 4,
    navigatorObj: { serviceWorker: swContainer },
    fetchFn: async () => ({
      status: 200,
      ok: true,
      headers: { get: () => null },
      arrayBuffer: async () => payload.buffer,
    }),
    setWebAssetManifest: async () => { appliedCount += 1; },
    onStateChange: (ev) => waitingEvents.push(ev),
  });
  assert.equal(await host.attach(), true);
  assert.equal(await host.attach(), true);
  assert.equal(registration._listeners.get('updatefound')?.length, 1);

  // Rejects disallowed non-https cross-origin / javascript: URLs.
  await assert.rejects(
    () => host._refreshAssetsLive({ version: '1.0.1', assets_manifest_url: 'http://evil.example/a.bin' }),
    /disallowed asset manifest URL/,
  );
  await assert.rejects(
    () => host._refreshAssetsLive({ version: '1.0.1', assets_manifest_url: 'javascript:alert(1)' }),
    /disallowed asset manifest URL/,
  );

  // Rejects oversized payload (> maxAssetBytes).
  await assert.rejects(
    () => host._refreshAssetsLive({ version: '1.0.1', assets_manifest_url: '/assets.bin' }),
    /exceeds max/,
  );

  // Rejects SHA-256 mismatch before invoking setWebAssetManifest.
  host.maxAssetBytes = 1024;
  await assert.rejects(
    () => host._refreshAssetsLive({
      version: '1.0.1',
      assets_manifest_url: 'https://cdn.example.com/assets.bin',
      assets_hash: '0'.repeat(64),
    }),
    /SHA-256 mismatch/,
  );
  assert.equal(appliedCount, 0);

  // Accepts valid https URL with matching SHA-256.
  await host._refreshAssetsLive({
    version: '1.0.1',
    assets_manifest_url: 'https://cdn.example.com/assets.bin',
    assets_hash: sha256Hex(payload),
  });
  assert.equal(appliedCount, 1);

  host.dispose();
  assert.equal(registration._listeners.get('updatefound')?.length, 0);
  assert.equal(swContainer._listeners.get('controllerchange')?.length, 0);
});

test('detects pre-existing waiting worker on attach and handles missing waiting worker / HTTP errors', async () => {
  const { swContainer, registration } = makeFakeSwEnv();
  const waitingWorker = { posted: [], postMessage(msg) { this.posted.push(msg); } };
  registration.waiting = waitingWorker;

  const host = createUpdaterWebHost({
    navigatorObj: { serviceWorker: swContainer },
    fetchFn: async () => ({ status: 503, ok: false, headers: { get: () => null } }),
    onReload: () => {},
  });

  assert.equal(await host.attach(), true);
  assert.equal(host.updateWaiting, true);
  assert.equal(host.applyUpdate(), true);
  assert.deepEqual(waitingWorker.posted, [NV_SKIP_WAITING_MESSAGE]);

  registration.waiting = null;
  assert.equal(host.applyUpdate(), false);
  await assert.rejects(() => host.pollManifest(), /503/);
  host.dispose();
});

test('failed asset-only install does NOT commit ETag/manifest and retries cleanly on next poll', async () => {
  const { swContainer } = makeFakeSwEnv();
  const requests = [];
  const nvamPayload = new Uint8Array([0x4e, 0x56, 0x41, 0x4d, 0x30, 0x30, 0x30, 0x31]);
  const nvamHash = sha256Hex(nvamPayload);
  let failCallback = true;
  let installedCount = 0;

  const makeResp = (status, body, etag) => ({
    status,
    ok: status >= 200 && status < 300,
    headers: { get: (k) => (k.toLowerCase() === 'etag' ? etag : null) },
    json: async () => body,
    arrayBuffer: async () => body.buffer,
  });

  const manifestV1 = {
    version: '1.0.0',
    revision: 'rev-1',
    sw_hash: 'sw-same',
    wasm_hash: 'wasm-same',
    assets_hash: 'old-hash',
    assets_manifest_url: '/assets-v1.nvmanifest',
  };
  const manifestV2 = {
    version: '1.0.1',
    revision: 'rev-2',
    sw_hash: 'sw-same',
    wasm_hash: 'wasm-same',
    assets_hash: nvamHash,
    assets_manifest_url: '/assets-v2.nvmanifest',
  };

  const plan = [
    makeResp(200, manifestV1, '"etag-v1"'),
    makeResp(200, manifestV2, '"etag-v2"'),
    makeResp(200, nvamPayload, null),
    makeResp(200, manifestV2, '"etag-v2"'),
    makeResp(200, nvamPayload, null),
    makeResp(304, null, '"etag-v2"'),
  ];

  const host = createUpdaterWebHost({
    navigatorObj: { serviceWorker: swContainer },
    fetchFn: async (url, init = {}) => {
      requests.push({ url, ifNoneMatch: init.headers?.['If-None-Match'] ?? null });
      return plan.shift();
    },
    setWebAssetManifest: async () => {
      if (failCallback) {
        failCallback = false;
        throw new Error('transient IDB write failure');
      }
      installedCount += 1;
    },
  });

  // Baseline fetch commits etag-v1.
  const r0 = await host.check();
  assert.equal(r0.available, false);
  assert.equal(host.etag, '"etag-v1"');

  // Asset-only update where setWebAssetManifest fails MUST NOT commit etag-v2 or manifestV2!
  await assert.rejects(() => host.check(), /transient IDB write failure/);
  assert.equal(host.etag, '"etag-v1"');
  assert.equal(host.currentManifest.version, '1.0.0');
  assert.equal(installedCount, 0);

  // Next poll MUST still send If-None-Match: "etag-v1" (not suppressed by 304!) and succeed.
  const r2 = await host.check();
  assert.equal(requests[3].ifNoneMatch, '"etag-v1"');
  assert.equal(r2.available, true);
  assert.equal(r2.kind, 'assets_only');
  assert.equal(r2.version, '1.0.1');
  assert.equal(r2.revision, 'rev-2');
  assert.equal(r2.assetsOnly, true);
  assert.equal(r2.applied, true);
  assert.equal(installedCount, 1);
  assert.equal(host.etag, '"etag-v2"');

  // Subsequent poll now sends "etag-v2" and handles 304 cleanly.
  const r3 = await host.check();
  assert.equal(requests[5].ifNoneMatch, '"etag-v2"');
  assert.equal(r3.available, false);
  host.dispose();
});

test('missing setWebAssetManifest callback fails explicitly on asset-only refresh', async () => {
  const { swContainer } = makeFakeSwEnv();
  const plan = [
    {
      status: 200, ok: true, headers: { get: () => '"e1"' },
      json: async () => ({ version: '1.0.0', sw_hash: 's1', wasm_hash: 'w1', assets_hash: 'a1', assets_manifest_url: '/a1.bin' }),
    },
    {
      status: 200, ok: true, headers: { get: () => '"e2"' },
      json: async () => ({ version: '1.0.1', sw_hash: 's1', wasm_hash: 'w1', assets_hash: 'a2', assets_manifest_url: '/a2.bin' }),
    },
  ];
  const host = createUpdaterWebHost({
    navigatorObj: { serviceWorker: swContainer },
    fetchFn: async () => plan.shift(),
  });
  await host.check();
  await assert.rejects(() => host.check(), /setWebAssetManifest callback is required/);
  assert.equal(host.etag, '"e1"');
  host.dispose();
});

test('UpdaterManager returns real WebServiceWorker UpdateInfo and routes apply without double-invoking native client', async () => {
  const { swContainer, registration } = makeFakeSwEnv();
  const waitingWorker = { posted: [], postMessage(msg) { this.posted.push(msg); } };
  registration.waiting = waitingWorker;

  let nativeCheckCalls = 0;
  let nativeApplyCalls = [];
  const fakeClient = {
    async check() {
      nativeCheckCalls += 1;
      return null;
    },
    async download(id) { return `native:${id}`; },
    cancelDownload() {},
    async apply(id, mode) {
      nativeApplyCalls.push({ id, mode });
      return {
        phase: UpdatePhase.RestartRequired,
        origin: InstallOrigin.Standalone,
        activeSlot: { slotName: 'a', version: '2.0.0', sequence: 1n, healthy: true, bootAttempts: 0, pendingSlot: null, nativeVersion: '1.0.0' },
        available: null,
        errorMessage: null,
      };
    },
    currentState() { throw new Error('unused'); },
    markHealthy() { throw new Error('unused'); },
    rollback() { throw new Error('unused'); },
    dispose() {},
  };

  const manifestResponses = [
    {
      status: 200, ok: true, headers: { get: () => '"m1"' },
      json: async () => ({ version: '2.4.0', revision: 'rev-42', sw_hash: 'sw-new', wasm_hash: 'wasm-new' }),
    },
  ];
  const manager = new UpdaterManager(fakeClient, {
    manifestUrl: '/sw-manifest.json',
    navigatorObj: { serviceWorker: swContainer },
    fetchFn: async () => manifestResponses.shift(),
    onReload: () => {},
  });

  // check() MUST return the real SW UpdateInfo instead of discarding it for fakeClient's null!
  const info = await manager.check();
  assert.ok(info !== null);
  assert.equal(info.kind, UpdateKind.WebServiceWorker);
  assert.equal(info.version, '2.4.0');
  assert.equal(info.providerId, 'web-service-worker');
  assert.equal(nativeCheckCalls, 0);

  // download() for web candidate does not invoke native client.
  assert.equal(await manager.download(info.updateId), info.updateId);

  // apply() for web candidate with Immediate activates waiting SW without calling native client.apply!
  const applyState = await manager.apply(info.updateId, ApplyMode.Immediate);
  assert.equal(applyState.phase, UpdatePhase.Applying);
  assert.equal(applyState.origin, InstallOrigin.WebPwa);
  assert.deepEqual(waitingWorker.posted, [NV_SKIP_WAITING_MESSAGE]);
  assert.equal(nativeApplyCalls.length, 0);

  // apply() for a native candidate routes strictly to native client without touching waiting SW!
  waitingWorker.posted.length = 0;
  const nativeState = await manager.apply('native-release-9', ApplyMode.Immediate);
  assert.equal(nativeState.phase, UpdatePhase.RestartRequired);
  assert.deepEqual(nativeApplyCalls, [{ id: 'native-release-9', mode: ApplyMode.Immediate }]);
  assert.equal(waitingWorker.posted.length, 0);

  manager.dispose();
});

test('code_revision distinguishes asset-only live refresh vs WASM-only and JS-only SW updates', async () => {
  const { swContainer, registration } = makeFakeSwEnv();
  const assetPayload = new Uint8Array([0x4e, 0x56, 0x41, 0x4d, 0x30, 0x30, 0x30, 0x31]);
  const assetHash2 = sha256Hex(assetPayload);
  let refreshedAssets = 0;
  let reloads = 0;

  const makeResp = (status, body, etag) => ({
    status,
    ok: status >= 200 && status < 300,
    headers: { get: (k) => (k.toLowerCase() === 'etag' ? etag : null) },
    json: async () => body,
    arrayBuffer: async () => body.buffer,
  });

  const plan = [
    // Baseline
    makeResp(200, {
      version: '1.0.0', revision: 'rev-1', code_revision: 'code-v1',
      sw_hash: 'sw-v1', wasm_hash: 'wasm-v1', js_hash: 'js-v1', html_hash: 'html-v1',
      assets_hash: 'assets-v1', assets_manifest_url: '/assets-v1.nvmanifest',
    }, '"e1"'),
    // Case 1: Asset-only change (overall revision changed, code_revision & sw_hash UNCHANGED)
    makeResp(200, {
      version: '1.0.1', revision: 'rev-2', code_revision: 'code-v1',
      sw_hash: 'sw-v1', wasm_hash: 'wasm-v1', js_hash: 'js-v1', html_hash: 'html-v1',
      assets_hash: assetHash2, assets_manifest_url: '/assets-v2.nvmanifest',
    }, '"e2"'),
    makeResp(200, assetPayload, null),
    // Case 2: WASM-only change (code_revision + wasm_hash + sw_hash change; assets_hash unchanged)
    makeResp(200, {
      version: '1.1.0', revision: 'rev-3', code_revision: 'code-v2-wasm',
      sw_hash: 'sw-v2', wasm_hash: 'wasm-v2', js_hash: 'js-v1', html_hash: 'html-v1',
      assets_hash: assetHash2, assets_manifest_url: '/assets-v2.nvmanifest',
    }, '"e3"'),
    // Case 3: JS-only change (code_revision + js_hash + sw_hash change; wasm_hash & assets_hash unchanged)
    makeResp(200, {
      version: '1.1.1', revision: 'rev-4', code_revision: 'code-v3-js',
      sw_hash: 'sw-v3', wasm_hash: 'wasm-v2', js_hash: 'js-v2', html_hash: 'html-v1',
      assets_hash: assetHash2, assets_manifest_url: '/assets-v2.nvmanifest',
    }, '"e4"'),
  ];

  const host = createUpdaterWebHost({
    navigatorObj: { serviceWorker: swContainer },
    fetchFn: async () => plan.shift(),
    setWebAssetManifest: async () => { refreshedAssets += 1; },
    onReload: () => { reloads += 1; },
  });

  await host.check();

  // Case 1: Asset-only refreshes live without SW activation or reload.
  const rAsset = await host.check();
  assert.equal(rAsset.available, true);
  assert.equal(rAsset.assetsOnly, true);
  assert.equal(rAsset.kind, 'assets_only');
  assert.equal(refreshedAssets, 1);
  assert.equal(reloads, 0);

  // Case 2: WASM-only change reports non-asset-only code/SW update and activates waiting worker.
  const rWasm = await host.check();
  assert.equal(rWasm.available, true);
  assert.equal(rWasm.assetsOnly, false);
  assert.equal(rWasm.kind, 'service_worker');
  assert.equal(refreshedAssets, 1);

  // Case 3: JS-only change (same wasm_hash & assets_hash) still changes code_revision -> SW update!
  const worker = new FakeEventTarget();
  worker.state = 'installing';
  worker.posted = [];
  worker.postMessage = (m) => worker.posted.push(m);
  registration.installing = worker;
  registration.dispatch('updatefound');
  worker.state = 'installed';
  registration.waiting = worker;
  worker.dispatch('statechange');

  const rJs = await host.check();
  assert.equal(rJs.available, true);
  assert.equal(rJs.assetsOnly, false);
  assert.equal(rJs.kind, 'service_worker');
  assert.equal(rJs.waiting, true);
  assert.equal(host.applyUpdate(), true);
  assert.deepEqual(worker.posted, [NV_SKIP_WAITING_MESSAGE]);
  swContainer.dispatch('controllerchange');
  assert.equal(reloads, 1);
  host.dispose();
});
