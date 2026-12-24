import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import { StorageBatch, StorageClient, StorageMethods, loadStorageWasm } from '../index.ts';

class MemoryStorageTransport implements NvServiceTransport {
  private readonly namespaces = new Map<string, Map<string, Uint8Array>>();
  calls = 0;

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== StorageClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    this.calls += 1;
    const r = new _nv.WireReader(request);
    const ns = r.readStr();
    const key = r.readBytes();
    if (!ns || ns.includes('..') || key.length === 0) {
      throw new _nv.DirectError(_nv.ModStatus.InvalidArg, 'invalid arg');
    }
    const keyHex = Array.from(key, (b) => b.toString(16).padStart(2, '0')).join('');
    switch (methodId) {
      case StorageMethods.get: {
        r.requireEnd();
        const found = this.namespaces.get(ns)?.get(keyHex);
        if (!found) return new Uint8Array([0]);
        const out = new Uint8Array(1 + found.length);
        out[0] = 1;
        out.set(found, 1);
        return out;
      }
      case StorageMethods.put: {
        const val = r.readBytes();
        r.requireEnd();
        let map = this.namespaces.get(ns);
        if (!map) {
          map = new Map<string, Uint8Array>();
          this.namespaces.set(ns, map);
        }
        map.set(keyHex, val.slice());
        return new Uint8Array(0);
      }
      case StorageMethods.delete: {
        r.requireEnd();
        const existed = this.namespaces.get(ns)?.delete(keyHex) ?? false;
        const w = new _nv.WireWriter();
        w.putBool(existed);
        return w.toBytes();
      }
      default:
        throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
    }
  }

  async invokeAsync(serviceId: number, methodId: number, request: Uint8Array): Promise<Uint8Array> {
    return this.invokeSync(serviceId, methodId, request);
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

function utf8(s: string): Uint8Array {
  return _nv.encodeUtf8Strict(s);
}

test('StorageClient.fromTransport over mock transport round-trips binary payloads, namespaces, and errors', () => {
  const tx = new MemoryStorageTransport();
  const client = StorageClient.fromTransport(tx);
  const key = 'ts:transport:key';
  const val = new Uint8Array([0x00, 0x01, 0x7f, 0x80, 0xfe, 0xff]);

  assert.equal(client.get('app', key), null);
  client.put('app', key, val);
  assert.deepEqual(client.get('app', key), val);
  assert.equal(client.get('other', key), null);
  assert.equal(client.delete('app', key), true);
  assert.equal(client.delete('app', key), false);

  assert.throws(
    () => client.put('app', new Uint8Array(0), val),
    (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.InvalidArg,
  );
  assert.ok(tx.calls >= 6);
});

test('strings are their UTF-8 bytes in keys and values', () => {
  const client = StorageClient.fromTransport(new MemoryStorageTransport());
  for (const text of ['account:alice', 'héllo 世界 🚀', 'a\0b']) {
    client.put('app', text, text);
    assert.deepEqual(client.get('app', utf8(text)), utf8(text));
    client.put('app', utf8(text), '');
    assert.deepEqual(client.get('app', text), new Uint8Array(0));
    assert.equal(client.delete('app', text), true);
  }
});

test('StorageClient.fromWasm + WasmServiceRouter execute live Rust DirectStorageEngine + StorageBatch in wasm32', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_STORAGE_WASM ||
    resolve(
      here,
      '../../../../../target/wasm32-unknown-unknown/debug/nativeview_storage.wasm',
    );
  if (!existsSync(wasmPath)) {
    t.skip(`WASM module not built (${wasmPath}); run cargo xtask module build storage --target wasm32-unknown-unknown`);
    return;
  }

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadStorageWasm(readFileSync(wasmPath), router);
  const client = loaded.client;
  const routedClient = StorageClient.fromTransport(router);

  try {
    const key = 'wasm_key';
    const binary = new Uint8Array([0x00, 0xde, 0xad, 0xbe, 0xef, 0x42]);

    assert.equal(client.get('prefs', key), null);
    client.put('prefs', key, binary);
    assert.deepEqual(client.get('prefs', key), binary);
    // Shared WasmServiceRouter sees the exact same loaded Rust WASM storage instance.
    assert.deepEqual(routedClient.get('prefs', key), binary);
    assert.equal(client.get('other_ns', key), null);

    // Coalesced multi-op StorageBatch with read-your-own-writes and delete.
    const batch = new StorageBatch();
    const kA = utf8('alpha');
    const kB = utf8('beta');
    batch.put('batch_ns', kA, utf8('first'));
    batch.put('batch_ns', kB, utf8('second'));
    const tokReadA = batch.get('batch_ns', kA);
    const tokDelA = batch.delete('batch_ns', kA);
    const tokReadAfter = batch.get('batch_ns', kA);

    const replies = client.submitBatch(batch);
    assert.deepEqual(replies.read(tokReadA), utf8('first'));
    assert.equal(replies.read(tokDelA), true);
    assert.equal(replies.read(tokReadAfter), null);
    assert.deepEqual(routedClient.get('batch_ns', kB), utf8('second'));

    // Validation error from Rust WAL engine propagates InvalidArg.
    assert.throws(
      () => client.put('../escape', key, binary),
      (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.InvalidArg,
    );

    assert.equal(routedClient.delete('prefs', key), true);
    assert.equal(client.delete('prefs', key), false);
    assert.equal(client.get('prefs', key), null);
  } finally {
    loaded.dispose();
  }
});

test('StorageClient.fromTransport over live Node-API libnv_runtime + libnativeview_storage cdylib', (t) => {
  if (!_nv.loadNapiAddon()) {
    t.skip('nv_host_napi.node not built; run `node packages/core/host-ts/napi/build.mjs`');
    return;
  }
  const rtPath = _nv.resolveRuntimeLibraryPath();
  if (!rtPath) {
    t.skip('libnv_runtime not built; run `cargo xtask module build storage --release`');
    return;
  }
  const here = dirname(fileURLToPath(import.meta.url));
  const ext = process.platform === 'darwin' ? 'dylib' : process.platform === 'win32' ? 'dll' : 'so';
  const prefix = process.platform === 'win32' ? '' : 'lib';
  const modCandidates = [
    process.env.NV_STORAGE_LIB,
    resolve(here, `../../../../../target/release/${prefix}nativeview_storage.${ext}`),
    resolve(here, `../../../../../target/debug/${prefix}nativeview_storage.${ext}`),
  ].filter((p): p is string => typeof p === 'string' && p.length > 0);
  const modPath = modCandidates.find((p) => existsSync(p));
  if (!modPath) {
    t.skip('libnativeview_storage not built; run `cargo xtask module build storage --release`');
    return;
  }

  const session = _nv.NapiRuntimeSession.open(rtPath);
  const mod = session.loadModule(modPath, {
    reregisterSymbol: 'nv_mod_storage_reregister_runtime',
    unregisterSymbol: 'nv_mod_storage_unregister_runtime',
  });
  const tx = session.createTransport(4102n);
  const client = StorageClient.fromTransport(tx);

  try {
    const key = 'napi_storage_key';
    const big = new Uint8Array(64 * 1024);
    for (let i = 0; i < big.length; i += 1) big[i] = (i * 19 + 5) & 0xff;

    assert.equal(client.get('napi_ns', key), null);
    client.put('napi_ns', key, big);
    const got = client.get('napi_ns', key);
    assert.ok(got !== null);
    assert.deepEqual(got, big);
    assert.equal(client.delete('napi_ns', key), true);
    assert.equal(client.get('napi_ns', key), null);

    assert.throws(
      () => client.put('../escape', key, big),
      (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.InvalidArg,
    );
  } finally {
    tx.dispose();
    mod.dispose();
    session.dispose();
  }
});
