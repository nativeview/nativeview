import { existsSync, readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import * as _nv from '@nativeview/host';
import { KdfPreset, VaultClient, loadVaultWasm } from '../../js/index.ts';

async function main(): Promise<void> {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_VAULT_WASM ||
    resolve(here, '../../../../../target/wasm32-unknown-unknown/debug/nativeview_vault.wasm');
  if (!existsSync(wasmPath)) {
    return;
  }

  const router = _nv.getDefaultWasmRouter();
  const loaded = await loadVaultWasm(readFileSync(wasmPath), router);

  try {
    // #region quickstart
    const vault = new VaultClient();
    const enc = new TextEncoder();
    const aad = enc.encode('note:1');
    const secret = enc.encode('encrypted note body');

    const key = vault.generateKey();
    try {
      const envelope = vault.sealWithKey(key, 'notes', aad, secret);
      const opened = vault.openWithKey(key, 'notes', aad, envelope);
      if (new TextDecoder().decode(opened) !== 'encrypted note body') {
        throw new Error('plaintext mismatch');
      }

      const recovery = vault.exportRecoveryKey(key);
      if (!recovery.startsWith('NVVK-')) throw new Error('bad recovery key');
    } finally {
      key.close();
    }

    const bundle = await vault.sealPortable(
      'correct horse battery staple',
      KdfPreset.FastForTests,
      aad,
      secret,
    );
    const unwrapped = await vault.openPortable('correct horse battery staple', aad, bundle);
    if (new TextDecoder().decode(unwrapped) !== 'encrypted note body') {
      throw new Error('portable mismatch');
    }
    // #endregion quickstart

    console.log('TypeScript VaultClient example passed');
  } finally {
    loaded.dispose();
  }
}

await main();
