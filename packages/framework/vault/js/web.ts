import * as _nv from '@nativeview/host';
import {
  MasterKeyHandle,
  VaultClient,
  VaultHandle,
  VaultMethods,
  decodeKdfPresetWire,
  encodeKdfParamsWire,
  type VaultDirectWasmExports,
} from './vault_hybrid.generated.ts';

export * from './vault_hybrid.generated.ts';

export interface LoadedVaultModule {
  readonly client: VaultClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

/**
 * Loads the standalone `nativeview_vault.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost`, wiring Web Crypto CSPRNG (`globalThis.crypto.getRandomValues`) for key
 * and nonce generation, and optionally registers `VaultClient.SERVICE_ID` on a shared
 * `WasmServiceRouter`.
 */
export async function loadVaultWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
): Promise<LoadedVaultModule> {
  const host = new _nv.DirectWasmHost();
  let wasmMemory: WebAssembly.Memory | null = null;

  const imports: WebAssembly.Imports = {
    ...host.imports(),
    nv_vault: {
      nv_vault_getrandom(ptr: number, len: number): number {
        const mem = wasmMemory;
        const cryptoApi = globalThis.crypto;
        if (!mem || !cryptoApi || typeof cryptoApi.getRandomValues !== 'function') {
          return -1;
        }
        const total = len >>> 0;
        const base = ptr >>> 0;
        if (total === 0) return 0;
        const view = new Uint8Array(mem.buffer, base, total);
        const maxChunk = 65536;
        for (let off = 0; off < total; off += maxChunk) {
          const end = Math.min(off + maxChunk, total);
          cryptoApi.getRandomValues(view.subarray(off, end));
        }
        return 0;
      },
    },
  };

  const instance = await _nv.instantiateWasmModule(source, imports);
  const exports = instance.exports as unknown as VaultDirectWasmExports;
  wasmMemory = exports.memory;

  const client = VaultClient.fromWasm(exports, host);
  let unregister: (() => void) | null = null;
  let disposed = false;

  const dispose = (): void => {
    if (disposed) return;
    disposed = true;
    const unreg = unregister;
    unregister = null;
    if (unreg) {
      unreg();
    } else {
      client.dispose();
    }
  };

  if (router) {
    unregister = router.register(VaultClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        switch (methodId) {
          case VaultMethods.generateKey: {
            if (request.byteLength !== 0) {
              throw new _nv.DirectError(_nv.ModStatus.Codec, 'expected empty request');
            }
            const h = client.generateKey();
            const w = new _nv.WireWriter();
            w.putU64(h.takeRawValue());
            return w.toBytes();
          }
          case VaultMethods.importRecoveryKey: {
            const recovery = _nv.decodeUtf8Strict(request);
            const h = client.importRecoveryKey(recovery);
            const w = new _nv.WireWriter();
            w.putU64(h.takeRawValue());
            return w.toBytes();
          }
          case VaultMethods.exportRecoveryKey: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            const out = client.exportRecoveryKey(new MasterKeyHandle(raw));
            return _nv.encodeUtf8Strict(out);
          }
          case VaultMethods.destroyKey: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            client.destroyKey(new MasterKeyHandle(raw));
            return new Uint8Array(0);
          }
          case VaultMethods.sealWithKey: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const domain = r.readStr();
            const aad = r.readBytes();
            const plaintext = r.readBytes();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            return client.sealWithKey(new MasterKeyHandle(raw), domain, aad, plaintext);
          }
          case VaultMethods.openWithKey: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const domain = r.readStr();
            const aad = r.readBytes();
            const envelope = r.readBytes();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            return client.openWithKey(new MasterKeyHandle(raw), domain, aad, envelope);
          }
          case VaultMethods.kdfParams: {
            const r = new _nv.WireReader(request);
            const preset = decodeKdfPresetWire(r);
            r.requireEnd();
            const params = client.kdfParams(preset);
            const w = new _nv.WireWriter();
            encodeKdfParamsWire(w, params);
            return w.toBytes();
          }
          case VaultMethods.openOrCreateKeychainVault: {
            const r = new _nv.WireReader(request);
            const service = r.readStr();
            const account = r.readStr();
            r.requireEnd();
            const h = client.openOrCreateKeychainVault(service, account);
            const w = new _nv.WireWriter();
            w.putU64(h.takeRawValue());
            return w.toBytes();
          }
          case VaultMethods.vaultRecoveryKey: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            return _nv.encodeUtf8Strict(client.vaultRecoveryKey(new VaultHandle(raw)));
          }
          case VaultMethods.rotateKeychainVault: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            return _nv.encodeUtf8Strict(client.rotateKeychainVault(new VaultHandle(raw)));
          }
          case VaultMethods.sealWithVault: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const domain = r.readStr();
            const aad = r.readBytes();
            const plaintext = r.readBytes();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            return client.sealWithVault(new VaultHandle(raw), domain, aad, plaintext);
          }
          case VaultMethods.openWithVault: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const domain = r.readStr();
            const aad = r.readBytes();
            const envelope = r.readBytes();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            return client.openWithVault(new VaultHandle(raw), domain, aad, envelope);
          }
          case VaultMethods.closeVault: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            client.closeVault(new VaultHandle(raw));
            return new Uint8Array(0);
          }
          default:
            throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown vault method ${methodId}`);
        }
      },
      async invokeAsync(
        methodId: number,
        request: Uint8Array,
        options?: _nv.DirectCallOptions,
      ): Promise<Uint8Array> {
        switch (methodId) {
          case VaultMethods.sealPortable: {
            const r = new _nv.WireReader(request);
            const passphrase = r.readStr();
            const preset = decodeKdfPresetWire(r);
            const aad = r.readBytes();
            const plaintext = r.readBytes();
            r.requireEnd();
            return await client.sealPortable(passphrase, preset, aad, plaintext, options);
          }
          case VaultMethods.openPortable: {
            const r = new _nv.WireReader(request);
            const passphrase = r.readStr();
            const aad = r.readBytes();
            const bundle = r.readBytes();
            r.requireEnd();
            return await client.openPortable(passphrase, aad, bundle, options);
          }
          default:
            throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown async vault method ${methodId}`);
        }
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}
