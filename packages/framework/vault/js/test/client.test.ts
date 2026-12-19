import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import { KdfPreset, VaultClient, loadVaultWasm } from '../index.ts';

test('VaultClient.fromWasm + WasmServiceRouter execute live Rust DirectVaultEngine in wasm32', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_VAULT_WASM ||
    resolve(here, '../../../../../target/wasm32-unknown-unknown/debug/nativeview_vault.wasm');
  if (!existsSync(wasmPath)) {
    t.skip(
      `WASM module not built (${wasmPath}); run cargo xtask module build vault --target wasm32-unknown-unknown`,
    );
    return;
  }

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadVaultWasm(readFileSync(wasmPath), router);
  const direct = loaded.client;
  const routed = VaultClient.fromTransport(router);
  const enc = new TextEncoder();

  try {
    for (const client of [direct, routed]) {
      const params = client.kdfParams(KdfPreset.FastForTests);
      assert.deepEqual(params, { memKib: 256, iterations: 1, parallelism: 1 });

      const aad = enc.encode('record:42');
      const secret = enc.encode('ts-wasm-vault-secret');

      const key = client.generateKey();
      let recovery: string;
      let envelope: Uint8Array;
      try {
        recovery = client.exportRecoveryKey(key);
        assert.ok(recovery.startsWith('NVVK-'));

        envelope = client.sealWithKey(key, 'notes', aad, secret);
        assert.deepEqual(client.openWithKey(key, 'notes', aad, envelope), secret);
        assert.throws(() => client.openWithKey(key, 'other', aad, envelope));

        const imported = client.importRecoveryKey(recovery);
        try {
          assert.deepEqual(client.openWithKey(imported, 'notes', aad, envelope), secret);
        } finally {
          imported.close();
        }

        const badRecovery =
          recovery.slice(0, -1) + (recovery.endsWith('A') ? 'B' : 'A');
        assert.throws(() => client.importRecoveryKey(badRecovery));
      } finally {
        key.close();
      }

      // Double-close and use-after-close fail with NullHandle.
      assert.throws(
        () => key.close(),
        (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.NullHandle,
      );
      assert.throws(
        () => client.exportRecoveryKey(key),
        (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.NullHandle,
      );

      // Async Argon2id portable bundle round-trip + wrong-passphrase rejection.
      const bundle = await client.sealPortable(
        'correct horse battery staple',
        KdfPreset.FastForTests,
        aad,
        secret,
      );
      const plain = await client.openPortable('correct horse battery staple', aad, bundle);
      assert.deepEqual(plain, secret);
      await assert.rejects(() => client.openPortable('wrong passphrase', aad, bundle));

      // Pre-aborted AbortSignal rejects immediately with Cancelled.
      const abort = new AbortController();
      abort.abort();
      await assert.rejects(
        () => client.sealPortable('pw', KdfPreset.FastForTests, aad, secret, { signal: abort.signal }),
        (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.Cancelled,
      );

      // Keychain vault returns Unsupported in wasm32.
      assert.throws(
        () => client.openOrCreateKeychainVault('com.example.test', 'primary'),
        (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.Unsupported,
      );
    }

    assert.throws(() => router.invokeSync(VaultClient.SERVICE_ID, 9999, new Uint8Array(0)));
  } finally {
    loaded.dispose();
  }
});
