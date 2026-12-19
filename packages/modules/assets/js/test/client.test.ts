import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import { AssetsClient, loadAssetsWasm } from '../index.ts';

test('AssetsClient.fromWasm + WasmServiceRouter execute live Rust DirectAssetsEngine in wasm32', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_ASSETS_WASM ||
    resolve(here, '../../../../../target/wasm32-unknown-unknown/debug/nativeview_assets.wasm');
  if (!existsSync(wasmPath)) {
    t.skip(
      `WASM module not built (${wasmPath}); run cargo xtask module build assets --target wasm32-unknown-unknown`,
    );
    return;
  }

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadAssetsWasm(readFileSync(wasmPath), router);
  const direct = loaded.client;
  const routed = AssetsClient.fromTransport(router);

  try {
    for (const client of [direct, routed]) {
      // 1. Path policy & web URL mapping.
      client.validateRelPath('icons/logo.png');
      assert.throws(() => client.validateRelPath('../secret.txt'));
      assert.equal(client.assetWebUrl('asset://icons/a b.png', null), 'assets/icons/a%20b.png');
      assert.equal(client.assetWebUrl('asset://icons/logo.svg', '/cdn/'), '/cdn/icons/logo.svg');
      assert.equal(client.assetWebUrl('https://example.com/a.png', null), null);
      assert.throws(
        () => client.assetWebUrl('asset://%2e%2e/secret.txt', null),
        (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.PermissionDenied,
      );

      // 2. Source handle lifecycle + wasm32 path validation + Unsupported filesystem load.
      const src = client.openSource({
        rootDir: null,
        cacheDir: null,
        cacheMaxBytes: 0n,
        maxAssetBytes: 0,
        allowLoopback: false,
      });
      try {
        assert.equal(client.lookupManifest(src, 'icons/logo.png'), null);
        assert.equal(client.remoteUrlFor(src, 'icons/logo.png'), null);
        assert.throws(
          () => client.load(src, 'asset://../secret.txt', 0),
          (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.PermissionDenied,
        );
        assert.throws(
          () => client.load(src, 'asset://icons/logo.png', 0),
          (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.Unsupported,
        );
        await assert.rejects(
          () => client.loadAsync(src, 'asset://icons/logo.png', 0),
          (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.Unsupported,
        );
      } finally {
        src.close();
      }

      // Double-close and use-after-close fail with NullHandle.
      assert.throws(
        () => src.close(),
        (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.NullHandle,
      );
      assert.throws(
        () => client.lookupManifest(src, 'icons/logo.png'),
        (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.NullHandle,
      );

      // Malformed manifest rejected with Codec.
      assert.throws(
        () => client.decodeManifest(new Uint8Array([1, 2, 3, 4])),
        (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.Codec,
      );
    }

    assert.throws(() => router.invokeSync(AssetsClient.SERVICE_ID, 9999, new Uint8Array(0)));
  } finally {
    loaded.dispose();
  }
});
