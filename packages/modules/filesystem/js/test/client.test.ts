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
  AccessMode,
  FilesystemClient,
  FilesystemMethods,
  GrantState,
  StandardPathKind,
  createBrowserFilesystemClient,
  registerBrowserFilesystemProvider,
  decodeSaveFileOptionsWire,
  encodeFilesystemCapabilitiesWire,
  type FilesystemProvider,
} from '../index.ts';

class MockFilesystemTransport implements NvServiceTransport {
  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    assert.equal(serviceId, FilesystemClient.SERVICE_ID);
    if (methodId === FilesystemMethods.capabilities) {
      const w = new WireWriter();
      encodeFilesystemCapabilitiesWire(w, {
        supportsAppStorage: true,
        supportsUserDirs: true,
        supportsPickFiles: true,
        supportsPickDirectories: true,
        supportsSaveInPlace: true,
        supportsFileIo: true,
        supportsPersistableGrants: true,
        supportsRawPaths: false,
      });
      return w.toBytes();
    }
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
    if (methodId === FilesystemMethods.readFile) {
      return new Uint8Array([0xde, 0xad, 0xbe, 0xef]);
    }
    if (
      methodId === FilesystemMethods.writeFile ||
      methodId === FilesystemMethods.deleteFile ||
      methodId === FilesystemMethods.releaseGrant
    ) {
      return new Uint8Array();
    }
    if (methodId === FilesystemMethods.persistGrant) {
      return new TextEncoder().encode('mock-grant-token');
    }
    if (methodId === FilesystemMethods.resolveGrant) {
      return new TextEncoder().encode('/mock/documents/v2.bin');
    }
    if (
      methodId === FilesystemMethods.checkGrant ||
      methodId === FilesystemMethods.requestGrant
    ) {
      return new Uint8Array([GrantState.Granted]);
    }
    throw new DirectError(ModStatus.Unsupported, 'unknown async');
  }

  async *events(): AsyncIterable<{ serviceId: number; eventId: number; flags: number; payload: Uint8Array }> {}
}

test('FilesystemClient over registered in-process provider handles v2 capabilities, I/O, grants, pick/save, and AbortSignal', async () => {
  const cancelledIds: number[] = [];
  const files = new Map<string, Uint8Array>();
  const grants = new Map<string, { uri: string; mode: AccessMode }>();
  let nextGrant = 1;

  const provider: FilesystemProvider = {
    capabilities() {
      return {
        supportsAppStorage: true,
        supportsUserDirs: true,
        supportsPickFiles: true,
        supportsPickDirectories: true,
        supportsSaveInPlace: true,
        supportsFileIo: true,
        supportsPersistableGrants: true,
        supportsRawPaths: true,
      };
    },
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
    async readFile(uri) {
      const bytes = files.get(uri);
      if (!bytes) throw new DirectError(ModStatus.NotFound, 'missing');
      return bytes;
    },
    async writeFile(uri, data) {
      files.set(uri, new Uint8Array(data));
    },
    async deleteFile(uri) {
      if (!files.delete(uri)) throw new DirectError(ModStatus.NotFound, 'missing');
    },
    async persistGrant(uri, mode) {
      const token = `js-grant-${nextGrant++}`;
      grants.set(token, { uri, mode });
      return token;
    },
    async resolveGrant(token) {
      const entry = grants.get(token);
      if (!entry) throw new DirectError(ModStatus.NotFound, 'missing token');
      return entry.uri;
    },
    async checkGrant(uri, mode) {
      for (const entry of grants.values()) {
        if (entry.uri === uri && (entry.mode === AccessMode.ReadWrite || mode === AccessMode.Read)) {
          return GrantState.Granted;
        }
      }
      return GrantState.Prompt;
    },
    async requestGrant(uri, mode) {
      grants.set(`req-${nextGrant++}`, { uri, mode });
      return GrantState.Granted;
    },
    async releaseGrant(token) {
      if (!grants.delete(token)) throw new DirectError(ModStatus.NotFound, 'missing token');
    },
    cancel(reqId) {
      cancelledIds.push(reqId);
    },
  };

  NvServiceRegistry.registerProvider(FilesystemClient.SERVICE_ID, provider);
  try {
    const client = new FilesystemClient();
    const caps = client.capabilities();
    assert.equal(caps.supportsFileIo, true);
    assert.equal(caps.supportsPersistableGrants, true);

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

    // File I/O + grants round-trip.
    const payload = new Uint8Array([1, 2, 3, 255]);
    await client.writeFile('/mem/docs/v2.bin', payload);
    assert.deepEqual(await client.readFile('/mem/docs/v2.bin'), payload);
    assert.equal(await client.checkGrant('/mem/docs/v2.bin', AccessMode.Read), GrantState.Prompt);
    const token = await client.persistGrant('/mem/docs/v2.bin', AccessMode.ReadWrite);
    assert.equal(await client.resolveGrant(token), '/mem/docs/v2.bin');
    assert.equal(await client.checkGrant('/mem/docs/v2.bin', AccessMode.ReadWrite), GrantState.Granted);
    assert.equal(await client.requestGrant('/mem/docs/v2.bin', AccessMode.Read), GrantState.Granted);
    await client.releaseGrant(token);
    await client.deleteFile('/mem/docs/v2.bin');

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

test('FilesystemClient.fromTransport over MockFilesystemTransport round-trips v2 methods', async () => {
  const client = FilesystemClient.fromTransport(new MockFilesystemTransport());
  const caps = client.capabilities();
  assert.equal(caps.supportsFileIo, true);
  assert.equal(caps.supportsRawPaths, false);
  assert.equal(client.standardPath(StandardPathKind.Documents), '/mock/documents');
  assert.deepEqual(
    await client.pickFiles({ title: null, initialDir: null, filters: [], allowMultiple: false, pickDirectories: false }),
    ['/mock/picked.txt'],
  );
  assert.equal(
    await client.saveFile({ title: null, defaultName: null, initialDir: null, filters: [] }),
    null,
  );
  assert.deepEqual(await client.readFile('/mock/v2.bin'), new Uint8Array([0xde, 0xad, 0xbe, 0xef]));
  await client.writeFile('/mock/v2.bin', new Uint8Array([1, 2]));
  await client.deleteFile('/mock/v2.bin');
  const tok = await client.persistGrant('/mock/v2.bin', AccessMode.ReadWrite);
  assert.equal(tok, 'mock-grant-token');
  assert.equal(await client.resolveGrant(tok), '/mock/documents/v2.bin');
  assert.equal(await client.checkGrant('/mock/v2.bin', AccessMode.Read), GrantState.Granted);
  assert.equal(await client.requestGrant('/mock/v2.bin', AccessMode.ReadWrite), GrantState.Granted);
  await client.releaseGrant(tok);
});

test('clients of one provider never share request ids', async () => {
  const ids: Array<number> = [];
  const provider = {
    readFile: async (_uri: string, requestId: number) => {
      ids.push(requestId);
      return new Uint8Array();
    },
  } as unknown as FilesystemProvider;
  await Promise.all([
    FilesystemClient.fromProvider(provider).readFile('a'),
    FilesystemClient.fromProvider(provider).readFile('b'),
  ]);
  assert.notEqual(ids[0], ids[1]);
});

test('the browser provider backs default, registered, and standalone clients', async () => {
  NvServiceRegistry.clear();
  try {
    // Node has no OPFS, so the browser host reports it as unsupported.
    const unsupported = (client: FilesystemClient) => {
      assert.equal(client.capabilities().supportsAppStorage, false);
      assert.throws(
        () => client.standardPath(StandardPathKind.Data),
        (err: unknown) => (err as { code?: number }).code === ModStatus.Unsupported,
      );
    };
    unsupported(createBrowserFilesystemClient());
    const provider = registerBrowserFilesystemProvider();
    assert.equal(NvServiceRegistry.provider(FilesystemClient.SERVICE_ID), provider);
    unsupported(new FilesystemClient());
  } finally {
    NvServiceRegistry.clear();
  }
});
