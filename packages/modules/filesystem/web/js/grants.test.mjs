import assert from 'node:assert/strict';
import test from 'node:test';

import { createHybridHostRuntime as makeRuntime } from '../../../../core/host-ts/src/runtime/direct_hybrid.ts';
import { domError, makeFakeDirectoryHandle, makeFakeDocument, makeFakeFileHandle, makeFakeIndexedDb, withGlobals } from './fakes.mjs';
import { createFilesystemHost } from './host.js';

test('IndexedDB grant lifecycle, permission queries, OPFS grants, and dispose()', async () => {
  const rt = makeRuntime();
  const host = createFilesystemHost(undefined, rt);
  const fakeIdb = makeFakeIndexedDb();

  let currentPerm = 'prompt';
  const permLog = [];
  const fsaHandle = makeFakeFileHandle('doc.txt', new TextEncoder().encode('persisted'), {
    queryPermission: async (desc) => {
      permLog.push(['query', desc.mode]);
      return currentPerm;
    },
    requestPermission: async (desc) => {
      permLog.push(['request', desc.mode]);
      currentPerm = 'granted';
      return currentPerm;
    },
  });
  const noPermHandle = makeFakeFileHandle('plain.txt', new Uint8Array([42]));

  await withGlobals(
    {
      navigator: { storage: { getDirectory: async () => makeFakeDirectoryHandle() } },
      indexedDB: fakeIdb,
      showOpenFilePicker: async () => [fsaHandle, noPermHandle],
      document: makeFakeDocument(),
    },
    async () => {
      // OPFS implicit grants.
      assert.equal(await host.persistGrant('opfs://data/a.txt', 2, 50), 'opfs://data/a.txt');
      assert.equal(await host.resolveGrant('opfs://data/a.txt', 51), 'opfs://data/a.txt');
      assert.equal(await host.checkGrant('opfs://data/a.txt', 2, 52), 1);
      assert.equal(await host.requestGrant('opfs://data/a.txt', 2, 53), 1);
      await host.releaseGrant('opfs://data/a.txt', 54);

      // FSA handles persisted in IndexedDB.
      const [uri, plainUri] = await host.pickFiles(
        { title: null, initialDir: null, filters: [], allowMultiple: true, pickDirectories: false },
        55,
      );
      assert.equal(await host.checkGrant(uri, 2, 56), 2); // Prompt
      assert.equal(await host.requestGrant(uri, 2, 57), 1); // Granted
      assert.equal(await host.checkGrant(uri, 1, 58), 1); // Granted
      assert.deepEqual(permLog, [
        ['query', 'readwrite'],
        ['request', 'readwrite'],
        ['query', 'read'],
      ]);

      // Fallback when queryPermission/requestPermission are absent -> Granted.
      assert.equal(await host.checkGrant(plainUri, 1, 59), 1);
      assert.equal(await host.requestGrant(plainUri, 2, 60), 1);

      const token = await host.persistGrant(uri, 2, 61);
      assert.match(token, /^nv-grant:\/\/.+/);

      // Resolve creates a fresh nv-file:// URI backed by the persisted handle.
      const resolvedUri = await host.resolveGrant(token, 62);
      assert.notEqual(resolvedUri, uri);
      assert.equal(new TextDecoder().decode(await host.readFile(resolvedUri, 63)), 'persisted');
      // Resolving the same token again reuses the registered entry.
      assert.equal(await host.resolveGrant(token, 62), resolvedUri);

      // Deleting the resolved file drops its entry; the token then resolves to a new one.
      await host.deleteFile(resolvedUri, 63);
      const reopened = await host.resolveGrant(token, 63);
      assert.notEqual(reopened, resolvedUri);

      // A connection the browser closed (cleared site data) is reopened on the next call.
      fakeIdb.connections[0].closed = true;
      fakeIdb.connections[0].onclose();
      assert.equal(await host.resolveGrant(token, 63), reopened);
      assert.equal(fakeIdb.connections.length, 2);

      // A connection closed without notice is replaced within the same call.
      fakeIdb.connections[1].closed = true;
      assert.equal(await host.resolveGrant(token, 63), reopened);
      assert.equal(fakeIdb.connections.length, 3);

      // The browser aborting a transaction is a failure, not an app cancel.
      fakeIdb.failNextCommit(domError('AbortError', 'evicted'));
      await assert.rejects(() => host.persistGrant(plainUri, 1, 63), (e) => e.code === rt.IoError);

      // A failed commit (quota) is an IoError and leaves the store usable.
      fakeIdb.failNextCommit(domError('QuotaExceededError', 'full'));
      await assert.rejects(() => host.persistGrant(plainUri, 1, 63), (e) => e.code === rt.IoError);
      assert.equal(fakeIdb.map.size, 1);

      // Release deletes from IndexedDB so subsequent resolve fails with NotFound.
      await host.releaseGrant(token, 64);
      await assert.rejects(() => host.resolveGrant(token, 65), (e) => e.code === rt.NotFound);
      await host.releaseGrant(token, 65); // Releasing again is a no-op.

      // cancel(requestId) settles an open permission prompt.
      fsaHandle.requestPermission = () => new Promise(() => {});
      const prompt = host.requestGrant(uri, 2, 65);
      host.cancel(65);
      await assert.rejects(() => prompt, (e) => e.code === rt.Cancelled);

      // dispose() cancels pending requests, clears entries, and closes IDB.
      let neverResolve;
      globalThis.showOpenFilePicker = () =>
        new Promise((r) => {
          neverResolve = r;
        });
      const pending = host.pickFiles(
        { title: null, initialDir: null, filters: [], allowMultiple: false, pickDirectories: false },
        66,
      );
      host.dispose();
      await assert.rejects(() => pending, (e) => e.code === rt.Cancelled);
      await assert.rejects(() => host.readFile(resolvedUri, 67), (e) => e.code === rt.NotFound);
      await Promise.resolve();
      assert.deepEqual(fakeIdb.connections.map((db) => db.closed), [true, true, true]);
      void neverResolve;
    },
  );
});

test('edge cases: abort on write error, subpath guards, Denied grants, and invalid tokens/modes', async () => {
  const rt = makeRuntime();
  const host = createFilesystemHost(undefined, rt);
  const fakeIdb = makeFakeIndexedDb();

  let aborted = false;
  const failingHandle = {
    kind: 'file',
    name: 'fail.bin',
    async getFile() {
      return { name: 'fail.bin', async arrayBuffer() { return new ArrayBuffer(0); } };
    },
    async createWritable() {
      return {
        async write() {
          throw domError('QuotaExceededError', 'disk full');
        },
        async close() {},
        async abort() {
          aborted = true;
        },
      };
    },
    async queryPermission() {
      return 'denied';
    },
  };
  const dirHandle = makeFakeDirectoryHandle('workspace');
  const unremovable = makeFakeFileHandle('keep.bin', new Uint8Array([1]), { removable: false });

  await withGlobals(
    {
      indexedDB: fakeIdb,
      showOpenFilePicker: async () => [failingHandle],
      showDirectoryPicker: async () => dirHandle,
    },
    async () => {
      const [fileUri] = await host.pickFiles(
        { title: null, initialDir: null, filters: [], allowMultiple: false, pickDirectories: false },
        70,
      );
      await assert.rejects(
        () => host.writeFile(fileUri, new Uint8Array([1, 2, 3]), 71),
        (e) => e.code === rt.IoError,
      );
      assert.equal(aborted, true);

      // Denied permission mapping & invalid AccessMode rejection.
      assert.equal(await host.checkGrant(fileUri, 1, 72), 3);
      await assert.rejects(() => host.persistGrant(fileUri, 1, 73), (e) => e.code === rt.PermissionDenied);
      await assert.rejects(() => host.checkGrant(fileUri, 99, 73), (e) => e.code === rt.InvalidArg);

      // Subpath beneath file handle is rejected.
      await assert.rejects(
        () => host.readFile(`${fileUri}/child.txt`, 74),
        (e) => e.code === rt.IoError,
      );
      await assert.rejects(
        () => host.writeFile(`${fileUri}/child.txt`, new Uint8Array([1]), 75),
        (e) => e.code === rt.IoError,
      );

      // Directory URI direct read/write rejected, persisted child grant roundtrips.
      const [dirUri] = await host.pickFiles(
        { title: null, initialDir: null, filters: [], allowMultiple: false, pickDirectories: true },
        76,
      );
      await assert.rejects(() => host.readFile(dirUri, 77), (e) => e.code === rt.IoError);
      await assert.rejects(
        () => host.writeFile(dirUri, new Uint8Array([1]), 78),
        (e) => e.code === rt.IoError,
      );

      // Without FileSystemHandle.remove(), deleteFile reports Unsupported and keeps the entry.
      globalThis.showOpenFilePicker = async () => [unremovable];
      const [keepUri] = await host.pickFiles(
        { title: null, initialDir: null, filters: [], allowMultiple: false, pickDirectories: false },
        78,
      );
      await assert.rejects(() => host.deleteFile(keepUri, 78), (e) => e.code === rt.Unsupported);
      assert.deepEqual(await host.readFile(keepUri, 78), new Uint8Array([1]));
      await assert.rejects(
        () => host.deleteFile(`${keepUri}/x`, 78),
        (e) => e.code === rt.IoError,
      );

      const childUri = `${dirUri}/docs/readme.txt`;
      await host.writeFile(childUri, new TextEncoder().encode('dir-child'), 79);
      const token = await host.persistGrant(childUri, 1, 80);
      const restored = await host.resolveGrant(token, 81);
      assert.equal(new TextDecoder().decode(await host.readFile(restored, 82)), 'dir-child');

      // Invalid grant tokens.
      for (const badToken of ['', 'bad-scheme', 'nv-grant://', 'nv-grant://a/b']) {
        await assert.rejects(() => host.resolveGrant(badToken, 83), (e) => e.code === rt.InvalidArg);
        await assert.rejects(() => host.releaseGrant(badToken, 84), (e) => e.code === rt.InvalidArg);
      }

      host.dispose();
    },
  );
});
