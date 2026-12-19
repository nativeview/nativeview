import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  ClipboardClient,
  ClipboardFormat,
  ClipboardMethods,
  createClipboardHost,
  decodeRichClipboardPayloadWire,
  encodeRichClipboardPayloadWire,
  type ClipboardProvider,
  type RichClipboardPayload,
} from '../index.ts';

class MemoryClipboardTransport implements NvServiceTransport {
  text: string | null = null;
  rich: RichClipboardPayload | null = null;
  png: Uint8Array | null = null;
  files: string[] | null = null;
  calls = 0;

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== ClipboardClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    this.calls += 1;
    switch (methodId) {
      case ClipboardMethods.readText:
      case ClipboardMethods.readTextAsync: {
        if (this.text === null) return new Uint8Array([0]);
        const b = _nv.encodeUtf8Strict(this.text);
        const out = new Uint8Array(1 + b.length);
        out[0] = 1;
        out.set(b, 1);
        return out;
      }
      case ClipboardMethods.writeText:
      case ClipboardMethods.writeTextAsync: {
        const s = _nv.decodeUtf8Strict(request);
        if (s.includes('\0')) throw new _nv.DirectError(_nv.ModStatus.InvalidArg, 'embedded NUL');
        this.text = s;
        this.rich = null;
        this.png = null;
        this.files = null;
        return new Uint8Array(0);
      }
      case ClipboardMethods.hasText: {
        const w = new _nv.WireWriter();
        w.putBool(this.text !== null && this.text.length > 0);
        return w.toBytes();
      }
      case ClipboardMethods.clear:
        this.text = null;
        this.rich = null;
        this.png = null;
        this.files = null;
        return new Uint8Array(0);
      case ClipboardMethods.readRich:
      case ClipboardMethods.readRichAsync: {
        const w = new _nv.WireWriter();
        if (this.rich === null) {
          w.putBool(false);
        } else {
          w.putBool(true);
          encodeRichClipboardPayloadWire(w, this.rich);
        }
        return w.toBytes();
      }
      case ClipboardMethods.writeRich:
      case ClipboardMethods.writeRichAsync: {
        const r = new _nv.WireReader(request);
        const payload = decodeRichClipboardPayloadWire(r);
        r.requireEnd();
        this.rich = payload;
        this.text = payload.plainText;
        return new Uint8Array(0);
      }
      case ClipboardMethods.hasFormat: {
        const r = new _nv.WireReader(request);
        const fmt = r.readU8();
        r.requireEnd();
        const ok =
          (fmt === ClipboardFormat.PlainText && (this.text !== null || this.rich?.plainText != null)) ||
          (fmt === ClipboardFormat.Html && this.rich?.html != null) ||
          (fmt === ClipboardFormat.Rtf && this.rich?.rtf != null) ||
          (fmt === ClipboardFormat.ImagePng && this.png !== null) ||
          (fmt === ClipboardFormat.FileList && this.files !== null);
        const w = new _nv.WireWriter();
        w.putBool(ok);
        return w.toBytes();
      }
      case ClipboardMethods.readImagePng:
      case ClipboardMethods.readImagePngAsync: {
        if (this.png === null) return new Uint8Array([0]);
        const out = new Uint8Array(1 + this.png.length);
        out[0] = 1;
        out.set(this.png, 1);
        return out;
      }
      case ClipboardMethods.writeImagePng:
      case ClipboardMethods.writeImagePngAsync:
        this.png = request.slice();
        return new Uint8Array(0);
      case ClipboardMethods.readFiles:
      case ClipboardMethods.readFilesAsync: {
        const w = new _nv.WireWriter();
        if (this.files === null) {
          w.putBool(false);
        } else {
          w.putBool(true);
          w.putU32(this.files.length);
          for (const f of this.files) w.putStr(f);
        }
        return w.toBytes();
      }
      case ClipboardMethods.writeFiles:
      case ClipboardMethods.writeFilesAsync: {
        const r = new _nv.WireReader(request);
        const n = r.readU32();
        const out: string[] = [];
        for (let i = 0; i < n; i += 1) out.push(r.readStr());
        r.requireEnd();
        if (out.length === 0) throw new _nv.DirectError(_nv.ModStatus.InvalidArg, 'empty');
        this.files = out;
        return new Uint8Array(0);
      }
      default:
        throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
    }
  }

  async invokeAsync(
    serviceId: number,
    methodId: number,
    request: Uint8Array,
    options?: { signal?: AbortSignal },
  ): Promise<Uint8Array> {
    if (options?.signal?.aborted) {
      throw new _nv.DirectError(_nv.ModStatus.Cancelled, 'aborted');
    }
    return this.invokeSync(serviceId, methodId, request);
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

test('ClipboardClient.fromHost calls same-language web host in process (zero FFI hop)', async () => {
  const host = createClipboardHost(undefined, {
    ..._nv.ModStatus,
    fail(code: _nv.ModStatus, message: string): _nv.HostError {
      return Object.assign(new Error(message), { code });
    },
    fromDomError(err: unknown, fallback: _nv.ModStatus): _nv.HostError {
      return Object.assign(new Error(String(err)), { code: fallback });
    },
    utf8ByteLen: _nv.utf8ByteLen,
    ownedSession: _nv.ownedSession,
  }) as unknown as ClipboardProvider;

  const client = ClipboardClient.fromProvider(host);
  assert.equal(client.hasText(), false);
  assert.equal(client.readText(), null);

  client.writeText('hello from TS ClipboardClient 🚀');
  assert.equal(client.hasText(), true);
  assert.equal(client.readText(), 'hello from TS ClipboardClient 🚀');

  const rich: RichClipboardPayload = { plainText: 'Rich TS', html: '<b>Rich TS</b>', rtf: null };
  client.writeRich(rich);
  assert.equal(client.hasFormat(ClipboardFormat.Html), true);
  assert.deepEqual(client.readRich(), rich);

  // Embedded NUL bytes and invalid PNGs must be rejected on `fromHost` just like Rust `ClipboardContract`.
  assert.throws(
    () => client.writeText('bad\0nul'),
    (e: unknown) => typeof e === 'object' && e !== null && 'code' in e && (e as { code: number }).code === _nv.ModStatus.InvalidArg,
  );
  assert.throws(
    () => client.writeRich({ plainText: null, html: '<b>\0</b>', rtf: null }),
    (e: unknown) => typeof e === 'object' && e !== null && 'code' in e && (e as { code: number }).code === _nv.ModStatus.InvalidArg,
  );
  assert.throws(
    () => client.writeImagePng(new Uint8Array([1, 2, 3, 4])),
    (e: unknown) => typeof e === 'object' && e !== null && 'code' in e && (e as { code: number }).code === _nv.ModStatus.InvalidArg,
  );

  const ac = new AbortController();
  ac.abort();
  let aborted = false;
  try {
    await client.readTextAsync({ signal: ac.signal });
  } catch (e: unknown) {
    aborted = e instanceof _nv.DirectError && e.code === _nv.ModStatus.Cancelled;
  }
  assert.equal(aborted, true);

  client.clear();
  assert.equal(client.hasText(), false);
});

test('ClipboardClient.fromTransport over mock transport round-trips wire payloads, async, AbortSignal, and errors', async () => {
  const tx = new MemoryClipboardTransport();
  const client = ClipboardClient.fromTransport(tx);

  assert.equal(client.hasText(), false);
  client.writeText('wire-\uFEFF-ts-🚀');
  assert.equal(client.readText(), 'wire-\uFEFF-ts-🚀');
  assert.equal(await client.readTextAsync(), 'wire-\uFEFF-ts-🚀');

  const rich: RichClipboardPayload = { plainText: 'p', html: '<i>h</i>', rtf: '{\\rtf1 r}' };
  await client.writeRichAsync(rich);
  assert.equal(client.hasFormat(ClipboardFormat.Rtf), true);
  assert.deepEqual(await client.readRichAsync(), rich);

  const png = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);
  await client.writeImagePngAsync(png);
  assert.deepEqual(await client.readImagePngAsync(), png);

  client.writeFiles(['/tmp/one.txt', '/tmp/two.png']);
  assert.deepEqual(await client.readFilesAsync(), ['/tmp/one.txt', '/tmp/two.png']);

  assert.throws(
    () => client.writeText('bad\0nul'),
    (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.InvalidArg,
  );

  client.clear();
  assert.equal(client.hasText(), false);
  assert.ok(tx.calls > 10);
});

test('ClipboardClient.fromTransport over live Node-API libnv_runtime + libnv_os_modules native OS clipboard', async (t) => {
  if (!_nv.loadNapiAddon()) {
    t.skip('nv_host_napi.node not built; run `node packages/core/host-ts/napi/build.mjs`');
    return;
  }
  const rtPath = _nv.resolveRuntimeLibraryPath();
  if (!rtPath) {
    t.skip('libnv_runtime not built; run `cargo build -p nativeview-runtime-cdylib`');
    return;
  }
  const here = dirname(fileURLToPath(import.meta.url));
  const ext = process.platform === 'darwin' ? 'dylib' : process.platform === 'win32' ? 'dll' : 'so';
  const prefix = process.platform === 'win32' ? '' : 'lib';
  const osModCandidates = [
    process.env.NV_OS_MODULES_LIB,
    resolve(here, `../../../../../target/os-modules-build/${prefix}nv_os_modules.${ext}`),
    resolve(here, `../../../../../target/release/${prefix}nv_os_modules.${ext}`),
    resolve(here, `../../../../../target/debug/${prefix}nv_os_modules.${ext}`),
  ].filter((p): p is string => typeof p === 'string' && p.length > 0);
  const osModPath = osModCandidates.find((p) => existsSync(p));
  if (!osModPath) {
    t.skip('libnv_os_modules not built; set NV_OS_MODULES_LIB or build cxx/os-modules');
    return;
  }

  const pbName = `io.github.nativeview.napi.clipboard.test.${process.pid ?? 0}.${Date.now()}`;
  const session = _nv.NapiRuntimeSession.open(rtPath);
  const osMods = session.attachOsModules(osModPath, { clipboardPasteboardName: pbName });
  const tx = session.createTransport(4103n);
  const client = ClipboardClient.fromTransport(tx);

  try {
    if (process.platform === 'darwin' || process.platform === 'win32') {
      client.clear();
      assert.equal(client.hasText(), false);
      assert.equal(client.readText(), null);

      const sample = 'live-napi-os-clipboard-🚀-' + 'A'.repeat(6000);
      client.writeText(sample);
      assert.equal(client.hasText(), true);
      assert.equal(client.readText(), sample);

      // Async round-trip through DirectWireBridgeRegistry -> NvOwnedBuf -> external ArrayBuffer.
      assert.equal(await client.readTextAsync(), sample);

      const rich: RichClipboardPayload = {
        plainText: 'Rich N-API',
        html: '<b>Rich N-API</b>',
        rtf: null,
      };
      client.writeRich(rich);
      assert.equal(client.hasFormat(ClipboardFormat.Html), true);
      const gotRich = client.readRich();
      assert.ok(gotRich !== null);
      assert.equal(gotRich.plainText, 'Rich N-API');
      assert.ok(gotRich.html?.includes('Rich N-API'));

      assert.throws(
        () => client.writeText('bad\0nul'),
        (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.InvalidArg,
      );

      client.clear();
      assert.equal(client.hasText(), false);
    } else {
      assert.throws(
        () => client.readText(),
        (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.Unsupported,
      );
    }
  } finally {
    tx.dispose();
    osMods.dispose();
    session.dispose();
  }
});
