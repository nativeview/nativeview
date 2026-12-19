import { existsSync, readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import * as _nv from '@nativeview/host';
import { AssetsClient, loadAssetsWasm } from '../../js/index.ts';

async function main(): Promise<void> {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_ASSETS_WASM ||
    resolve(here, '../../../../../target/wasm32-unknown-unknown/debug/nativeview_assets.wasm');
  if (!existsSync(wasmPath)) {
    return;
  }

  const router = _nv.getDefaultWasmRouter();
  const loaded = await loadAssetsWasm(readFileSync(wasmPath), router);

  try {
    // #region quickstart
    const assets = new AssetsClient();

    assets.validateRelPath('icons/logo.png');

    const webUrl = assets.assetWebUrl('asset://icons/a b.png', null);
    if (webUrl !== 'assets/icons/a%20b.png') {
      throw new Error(`unexpected web url: ${webUrl}`);
    }

    const source = assets.openSource({
      rootDir: null,
      cacheDir: null,
      cacheMaxBytes: 0n,
      maxAssetBytes: 0,
      allowLoopback: false,
    });
    try {
      const entry = assets.lookupManifest(source, 'icons/logo.png');
      if (entry !== null && entry.relPath !== 'icons/logo.png') {
        throw new Error('unexpected manifest entry');
      }
    } finally {
      source.close();
    }
    // #endregion quickstart

    console.log(`TypeScript AssetsClient example passed (${webUrl})`);
  } finally {
    loaded.dispose();
  }
}

await main();
