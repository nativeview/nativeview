import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  DirectError,
  ModStatus,
  NvServiceRegistry,
  WireReader,
  WireWriter,
  type NvServiceTransport,
} from '@nativeview/host';
import {
  FilesystemClient,
  FilesystemMethods,
  StandardPathKind,
  decodeSaveFileOptionsWire,
  type FilesystemProvider,
} from '../index.ts';

class MockFilesystemTransport implements NvServiceTransport {
  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    assert.equal(serviceId, FilesystemClient.SERVICE_ID);
    if (methodId === FilesystemMethods.standardPath) {
      const r = new WireReader(request);
      const kind = r.readU8();
      r.requireEnd();
      if (kind === StandardPathKind.Downloads) {
        throw new DirectError(ModStatus.Unsupported, 'unsupported');
      }
      return new TextEncoder().encode('/mock/documents');
    }
    throw new DirectError(ModStatus.Unsupported, 'unknown sync');
  }

  async invokeAsync(
    serviceId: number,
    methodId: number,
    request: Uint8Array,
    options?: { signal?: AbortSignal },
  ): Promise<Uint8Array> {
    assert.equal(serviceId, FilesystemClient.SERVICE_ID);
    if (options?.signal?.aborted) {
      throw new DirectError(ModStatus.Cancelled, 'aborted');
    }
    if (methodId === FilesystemMethods.pickFiles) {
      const w = new WireWriter();
      w.putU32(1);
      w.putStr('/mock/picked.txt');
      return w.toBytes();
    }
    if (methodId === FilesystemMethods.saveFile) {
      const r = new WireReader(request);
      const opts = decodeSaveFileOptionsWire(r);
      r.requireEnd();
      if (opts.defaultName === null) return new Uint8Array([0]);
      const encoded = new TextEncoder().encode(`/mock/${opts.defaultName}`);
      const out = new Uint8Array(1 + encoded.length);
      out[0] = 1;
      out.set(encoded, 1);
      return out;
    }
    throw new DirectError(ModStatus.Unsupported, 'unknown async');
  }

  async *events(): AsyncIterable<{ serviceId: number; eventId: number; flags: number; payload: Uint8Array }> {}
}

test('FilesystemClient over registered in-process provider handles paths, pick/save, and AbortSignal', async () => {
  const cancelledIds: number[] = [];
  const provider: FilesystemProvider = {
    standardPath(kind) {
      if (kind === StandardPathKind.Downloads) {
        throw new DirectError(ModStatus.Unsupported, 'unsupported');
      }
      return '/mem/documents';
    },
    async pickFiles(opts) {
      return [opts.initialDir ? `${opts.initialDir}/demo.txt` : '/mem/demo.txt'];
    },
    async saveFile(opts) {
      return opts.defaultName ? `/mem/${opts.defaultName}` : null;
    },
    cancel(reqId) {
      cancelledIds.push(reqId);
    },
  };

  NvServiceRegistry.registerProvider(FilesystemClient.SERVICE_ID, provider);
  try {
    const client = new FilesystemClient();
    assert.equal(client.standardPath(StandardPathKind.Documents), '/mem/documents');
    assert.throws(
      () => client.standardPath(StandardPathKind.Downloads),
      (err: unknown) => err instanceof DirectError && err.code === ModStatus.Unsupported,
    );

    const picked = await client.pickFiles({
      title: 'Open',
      initialDir: '/mem/docs',
      filters: [{ name: 'Text', extensions: ['txt'] }],
      allowMultiple: false,
      pickDirectories: false,
    });
    assert.deepEqual(picked, ['/mem/docs/demo.txt']);

    const saved = await client.saveFile({
      title: 'Save',
      defaultName: 'report.txt',
      initialDir: null,
      filters: [],
    });
    assert.equal(saved, '/mem/report.txt');

    const ac = new AbortController();
    ac.abort();
    await assert.rejects(
      () =>
        client.pickFiles(
          { title: null, initialDir: null, filters: [], allowMultiple: false, pickDirectories: false },
          { signal: ac.signal },
        ),
      (err: unknown) => err instanceof DirectError && err.code === ModStatus.Cancelled,
    );
    assert.equal(cancelledIds.length, 0);
  } finally {
    NvServiceRegistry.clear();
  }
});

test('FilesystemClient.fromTransport over MockFilesystemTransport round-trips', async () => {
  const client = FilesystemClient.fromTransport(new MockFilesystemTransport());
  assert.equal(client.standardPath(StandardPathKind.Documents), '/mock/documents');
  assert.deepEqual(
    await client.pickFiles({ title: null, initialDir: null, filters: [], allowMultiple: false, pickDirectories: false }),
    ['/mock/picked.txt'],
  );
  assert.equal(
    await client.saveFile({ title: null, defaultName: null, initialDir: null, filters: [] }),
    null,
  );
});
