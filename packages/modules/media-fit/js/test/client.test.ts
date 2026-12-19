import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import {
  ImageFit,
  ImageSampling,
  MediaFitClient,
  MediaFitMethods,
  ResolvedSampling,
  loadMediaFitWasm,
  type Framing,
} from '../index.ts';

function plainFraming(fit: ImageFit): Framing {
  return {
    fit,
    position: { x: 0.5, y: 0.5 },
    viewBox: { x: 0.0, y: 0.0, w: 1.0, h: 1.0 },
  };
}

test('MediaFitClient.fromWasm + WasmServiceRouter execute live Rust DirectMediaFitEngine in wasm32', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_MEDIA_FIT_WASM ||
    resolve(
      here,
      '../../../../../target/wasm32-unknown-unknown/debug/nativeview_media_fit.wasm',
    );
  if (!existsSync(wasmPath)) {
    t.skip(
      `WASM module not built (${wasmPath}); run cargo xtask module build media-fit --target wasm32-unknown-unknown`,
    );
    return;
  }

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadMediaFitWasm(readFileSync(wasmPath), router);
  const direct = loaded.client;
  const routed = MediaFitClient.fromTransport(router);

  try {
    for (const client of [direct, routed]) {
      // 1. Cover placement
      const cover = client.computePlacement(0, 0, 100, 100, 200, 100, plainFraming(ImageFit.Cover));
      assert.ok(cover !== null);
      assert.equal(cover.srcX, 50);
      assert.equal(cover.srcY, 0);
      assert.equal(cover.srcW, 100);
      assert.equal(cover.srcH, 100);
      assert.equal(cover.dstW, 100);
      assert.equal(cover.dstH, 100);

      // 2. ViewBox crop + ObjectPosition::TOP
      const cropped = client.computePlacement(0, 0, 100, 100, 200, 100, {
        fit: ImageFit.Contain,
        position: { x: 0.5, y: 0.0 },
        viewBox: { x: 0.0, y: 0.0, w: 0.5, h: 0.5 },
      });
      assert.ok(cropped !== null);
      assert.equal(cropped.srcW, 100);
      assert.equal(cropped.srcH, 50);
      assert.equal(cropped.dstY, 0);
      assert.equal(cropped.dstW, 100);
      assert.equal(cropped.dstH, 50);

      // Invalid dimensions return null
      assert.equal(client.computePlacement(0, 0, 0, 100, 200, 100, plainFraming(ImageFit.Cover)), null);

      // 3. computePlacementScaled
      const scaled = client.computePlacementScaled(0, 0, 100, 100, 400, 200, 200, 100, plainFraming(ImageFit.Cover));
      assert.ok(scaled !== null);
      assert.equal(scaled.srcX, 50);
      assert.equal(scaled.srcW, 100);
      assert.equal(scaled.srcH, 100);

      // 4. computeScaledDimensions
      const dims = client.computeScaledDimensions(4000, 2000, 512);
      assert.deepEqual(dims, { width: 512, height: 256 });
      assert.deepEqual(client.computeScaledDimensions(100, 50, 512), { width: 100, height: 50 });

      // 5. resolveSamplingMode
      assert.equal(client.resolveSamplingMode(ImageSampling.Auto, false, true), ResolvedSampling.Trilinear);
      assert.equal(client.resolveSamplingMode(ImageSampling.High, false, false), ResolvedSampling.Cubic);
      assert.equal(client.resolveSamplingMode(ImageSampling.Auto, true, false), ResolvedSampling.Nearest);

      // 6. computeMatrixSamplingFlags
      assert.deepEqual(
        client.computeMatrixSamplingFlags(1, 0, 0, 1, 0, 0, 1, 64, 64, 64, 64, true),
        { isExact: true, isMinifying: false },
      );

      // 7. parseImageFit & parseImageSampling
      assert.equal(client.parseImageFit('  SCALE-DOWN '), ImageFit.ScaleDown);
      assert.equal(client.parseImageFit('stretch'), ImageFit.Fill);
      assert.equal(client.parseImageFit('unknown'), null);
      assert.equal(client.parseImageSampling('pixelated'), ImageSampling.Nearest);
      assert.equal(client.parseImageSampling('high-quality'), ImageSampling.High);
      assert.equal(client.parseImageSampling('bogus'), null);
    }

    // 8. Malformed wire rejection on router
    assert.throws(() => {
      router.invokeSync(MediaFitClient.SERVICE_ID, MediaFitMethods.computePlacement, new Uint8Array([1, 2, 3]));
    });
    assert.throws(() => {
      router.invokeSync(MediaFitClient.SERVICE_ID, 9999, new Uint8Array(0));
    });
  } finally {
    loaded.dispose();
  }
});

test('MediaFitClient.fromTransport over live Node-API libnv_runtime + libnativeview_media_fit cdylib', (t) => {
  if (!_nv.loadNapiAddon()) {
    t.skip('nv_host_napi.node not built; run `node packages/core/host-ts/napi/build.mjs`');
    return;
  }
  const rtPath = _nv.resolveRuntimeLibraryPath();
  if (!rtPath) {
    t.skip('libnv_runtime not built; run `cargo xtask module build media-fit --release`');
    return;
  }
  const here = dirname(fileURLToPath(import.meta.url));
  const ext = process.platform === 'darwin' ? 'dylib' : process.platform === 'win32' ? 'dll' : 'so';
  const prefix = process.platform === 'win32' ? '' : 'lib';
  const modCandidates = [
    process.env.NV_MEDIA_FIT_LIB,
    resolve(here, `../../../../../target/release/${prefix}nativeview_media_fit.${ext}`),
    resolve(here, `../../../../../target/debug/${prefix}nativeview_media_fit.${ext}`),
  ].filter((p): p is string => typeof p === 'string' && p.length > 0);
  const modPath = modCandidates.find((p) => existsSync(p));
  if (!modPath) {
    t.skip('libnativeview_media_fit not built; run `cargo xtask module build media-fit --release`');
    return;
  }

  const session = _nv.NapiRuntimeSession.open(rtPath);
  const mod = session.loadModule(modPath, {
    reregisterSymbol: 'nv_mod_media_fit_reregister_runtime',
    unregisterSymbol: 'nv_mod_media_fit_unregister_runtime',
  });
  const tx = session.createTransport(4101n);
  const client = MediaFitClient.fromTransport(tx);

  try {
    const cover = client.computePlacement(0, 0, 100, 100, 200, 100, plainFraming(ImageFit.Cover));
    assert.ok(cover !== null);
    assert.equal(cover.srcX, 50);
    assert.equal(cover.srcW, 100);
    assert.equal(cover.srcH, 100);
    assert.equal(client.computePlacement(0, 0, 0, 100, 200, 100, plainFraming(ImageFit.Cover)), null);
    assert.deepEqual(client.computeScaledDimensions(4000, 2000, 512), { width: 512, height: 256 });
    assert.equal(client.resolveSamplingMode(ImageSampling.High, false, false), ResolvedSampling.Cubic);
    assert.deepEqual(
      client.computeMatrixSamplingFlags(1, 0, 0, 1, 0, 0, 1, 64, 64, 64, 64, true),
      { isExact: true, isMinifying: false },
    );
    assert.equal(client.parseImageFit('  SCALE-DOWN '), ImageFit.ScaleDown);
    assert.equal(client.parseImageSampling('pixelated'), ImageSampling.Nearest);
    assert.equal(client.parseImageFit('bogus'), null);
  } finally {
    tx.dispose();
    mod.dispose();
    session.dispose();
  }

  // Zero-arg `new MediaFitClient()` auto-resolves to the native Node-API runtime in Node.
  _nv.NvServiceRegistry.clear();
  _nv.disposeDefaultNativeRuntime();
  _nv.NvServiceRegistry.restoreDefaults();
  try {
    const autoClient = new MediaFitClient();
    assert.deepEqual(autoClient.computeScaledDimensions(4000, 2000, 512), { width: 512, height: 256 });
  } finally {
    _nv.disposeDefaultNativeRuntime();
    _nv.NvServiceRegistry.clear();
    _nv.NvServiceRegistry.restoreDefaults();
  }
});
