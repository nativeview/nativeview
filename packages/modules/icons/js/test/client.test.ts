import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import {
  IconsClient,
  IconsMethods,
  MemoryPressure,
  loadIconsWasm,
  type IconPackBuildInput,
} from '../index.ts';

const SEARCH_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/></svg>';
const ARROW_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M5 12h14"/><path d="m12 5 7 7-7 7"/></svg>';

function sampleBuildInput(): IconPackBuildInput {
  return {
    prefix: 'lucide',
    licenseSpdx: 'ISC',
    author: 'Lucide Contributors',
    version: '0.460.0',
    includeNames: true,
    icons: [
      { name: 'search', svgMarkup: SEARCH_SVG, flags: 0 },
      { name: 'arrow-right', svgMarkup: ARROW_SVG, flags: 1 },
    ],
  };
}

test('IconsClient.fromWasm + WasmServiceRouter execute live Rust DirectIconsEngine in wasm32', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_ICONS_WASM ||
    resolve(here, '../../../../../target/wasm32-unknown-unknown/debug/nativeview_icons.wasm');
  if (!existsSync(wasmPath)) {
    t.skip(
      `WASM module not built (${wasmPath}); run cargo xtask module build icons --target wasm32-unknown-unknown`,
    );
    return;
  }

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadIconsWasm(readFileSync(wasmPath), router);
  const direct = loaded.client;
  const routed = IconsClient.fromTransport(router);

  try {
    for (const client of [direct, routed]) {
      const packBytes = client.buildPack(sampleBuildInput());
      assert.ok(packBytes.byteLength > 56);
      assert.equal(String.fromCharCode(...packBytes.slice(0, 4)), 'NVIP');

      const inspected = client.inspectPack(packBytes);
      assert.equal(inspected.prefix, 'lucide');
      assert.equal(inspected.licenseSpdx, 'ISC');
      assert.equal(inspected.iconCount, 2);
      assert.equal(inspected.hasNames, true);

      const registry = client.createRegistry();
      try {
        const mounted = client.mountPack(registry, packBytes);
        assert.equal(mounted.prefix, 'lucide');

        const names = [...client.listPackNames(registry, 'lucide')].sort();
        assert.deepEqual(names, ['arrow-right', 'search']);

        assert.deepEqual(client.suggest(registry, 'lucide', 'serch', 3), ['search']);

        const resolved = client.resolve(registry, 'lucide:arrow-right', 24, 24, 0x38bdf8ff);
        assert.ok(resolved !== null);
        assert.equal(resolved.fullId, 'lucide:arrow-right');
        assert.equal(resolved.mirrorRtl, true);
        assert.ok(resolved.svgWords.length > 0);
        assert.ok(resolved.inlineSvg.startsWith('<svg '));
        assert.ok(resolved.inlineSvg.includes('#38bdf8'));

        assert.equal(client.resolve(registry, 'lucide:missing', 24, 24, null), null);
        assert.equal(client.isDirectionalName('chevron-right'), true);
        assert.equal(client.isDirectionalName('search'), false);
        assert.deepEqual(client.splitId('lucide:search'), { prefix: 'lucide', name: 'search' });
        assert.equal(client.splitId('../bad:id'), null);

        assert.equal(client.trimMemory(registry, MemoryPressure.Moderate), 0);
        assert.equal(client.trimMemory(registry, MemoryPressure.Critical), 1);
        assert.equal(client.unmountPack(registry, 'lucide'), false);

        client.mountPack(registry, packBytes);
        assert.equal(client.unmountPack(registry, 'lucide'), true);
      } finally {
        registry.close();
      }

      // Use-after-close and double-close rejected with NullHandle.
      assert.throws(
        () => registry.close(),
        (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.NullHandle,
      );
      assert.throws(
        () => client.listPackNames(registry, 'lucide'),
        (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.NullHandle,
      );
    }

    // Malformed pack bytes & unknown method rejected cleanly.
    assert.throws(() => routed.inspectPack(new Uint8Array([1, 2, 3, 4])));
    assert.throws(() => router.invokeSync(IconsClient.SERVICE_ID, 9999, new Uint8Array(0)));
    assert.throws(() =>
      router.invokeSync(IconsClient.SERVICE_ID, IconsMethods.mountPack, new Uint8Array([1, 2, 3])),
    );
  } finally {
    loaded.dispose();
  }
});
