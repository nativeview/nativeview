import assert from 'node:assert/strict';
import test from 'node:test';

import { createHybridHostRuntime as makeRuntime } from '../../../../core/host-ts/src/runtime/direct_hybrid.ts';
import { domError, makeFakeDirectoryHandle, makeFakeDocument, makeFakeFileHandle, makeFakeIndexedDb, withGlobals } from './fakes.mjs';
import { createFilesystemHost } from './host.js';
import { DOWNLOAD_URL_TTL_MS, buildFsaTypes } from './pickers.js';

test('capabilities and standardPath reflect browser feature detection', async () => {
  const rt = makeRuntime();
  const host = createFilesystemHost(undefined, rt);

  await withGlobals(
    {
      navigator: { storage: { getDirectory: async () => makeFakeDirectoryHandle() } },
      showOpenFilePicker: async () => [],
      showDirectoryPicker: async () => makeFakeDirectoryHandle(),
      showSaveFilePicker: async () => makeFakeFileHandle('out.txt'),
      indexedDB: makeFakeIndexedDb(),
      document: makeFakeDocument(),
    },
    () => {
      assert.deepEqual(host.capabilities(), {
        supportsAppStorage: true,
        supportsUserDirs: false,
        supportsPickFiles: true,
        supportsPickDirectories: true,
        supportsSaveInPlace: true,
        supportsFileIo: true,
        supportsPersistableGrants: true,
        supportsRawPaths: false,
      });
      assert.equal(host.standardPath(1), 'opfs://data');
      assert.equal(host.standardPath(2), 'opfs://cache');
      assert.equal(host.standardPath(3), 'opfs://config');
      assert.equal(host.standardPath(4), 'opfs://temp');
      assert.throws(() => host.standardPath(5), (e) => e.code === rt.Unsupported);
      assert.throws(() => host.standardPath(6), (e) => e.code === rt.Unsupported);
      assert.throws(() => host.standardPath(99), (e) => e.code === rt.InvalidArg);
    },
  );

  // Firefox/Safari fallback: DOM + OPFS + IDB, no FSA pickers.
  await withGlobals(
    {
      navigator: { storage: { getDirectory: async () => makeFakeDirectoryHandle() } },
      showOpenFilePicker: undefined,
      showDirectoryPicker: undefined,
      showSaveFilePicker: undefined,
      indexedDB: makeFakeIndexedDb(),
      document: makeFakeDocument(),
    },
    () => {
      assert.deepEqual(host.capabilities(), {
        supportsAppStorage: true,
        supportsUserDirs: false,
        supportsPickFiles: true,
        supportsPickDirectories: true,
        supportsSaveInPlace: false,
        supportsFileIo: true,
        supportsPersistableGrants: false,
        supportsRawPaths: false,
      });
    },
  );

  // Bare headless environment without OPFS/DOM/FSA/IDB.
  await withGlobals(
    {
      navigator: {},
      showOpenFilePicker: undefined,
      showDirectoryPicker: undefined,
      showSaveFilePicker: undefined,
      indexedDB: undefined,
      document: undefined,
    },
    () => {
      assert.deepEqual(host.capabilities(), {
        supportsAppStorage: false,
        supportsUserDirs: false,
        supportsPickFiles: false,
        supportsPickDirectories: false,
        supportsSaveInPlace: false,
        supportsFileIo: false,
        supportsPersistableGrants: false,
        supportsRawPaths: false,
      });
      assert.throws(() => host.standardPath(1), (e) => e.code === rt.Unsupported);
    },
  );

  // Safari 15.2 to 18: OPFS directories without `createWritable` are not usable app storage.
  await withGlobals(
    {
      navigator: { storage: { getDirectory: async () => makeFakeDirectoryHandle() } },
      FileSystemFileHandle: class {},
    },
    async () => {
      assert.equal(host.capabilities().supportsAppStorage, false);
      assert.throws(() => host.standardPath(1), (e) => e.code === rt.Unsupported);
      await assert.rejects(
        () => host.writeFile('opfs://data/a', new Uint8Array(), 1),
        (e) => e.code === rt.Unsupported,
      );
      await assert.rejects(() => host.persistGrant('opfs://data/a', 2, 1), (e) => e.code === rt.Unsupported);
      await assert.rejects(() => host.resolveGrant('opfs://data/a', 1), (e) => e.code === rt.Unsupported);
      assert.equal(await host.checkGrant('opfs://data/a', 1, 1), 4);
    },
  );
});

test('OPFS readFile, writeFile, deleteFile, and URI traversal/NUL rejection', async () => {
  const rt = makeRuntime();
  const opfsRoot = makeFakeDirectoryHandle('opfs');
  const host = createFilesystemHost(undefined, rt);

  await withGlobals(
    {
      navigator: { storage: { getDirectory: async () => opfsRoot } },
    },
    async () => {
      const backing = new Uint8Array([0, 10, 20, 30, 40, 255]);
      const slice = backing.subarray(1, 5); // Test subarray byteOffset/byteLength handling.
      await host.writeFile('opfs://data/nested/sub/note.bin', slice, 1);
      const read = await host.readFile('opfs://data/nested/sub/note.bin', 2);
      assert.deepEqual(read, new Uint8Array([10, 20, 30, 40]));

      await host.deleteFile('opfs://data/nested/sub/note.bin', 3);
      await assert.rejects(
        () => host.readFile('opfs://data/nested/sub/note.bin', 4),
        (e) => e.code === rt.NotFound,
      );

      // Directories are never read or deleted as files (IoError, like native leaves).
      await host.writeFile('opfs://data/keep/inner.txt', new Uint8Array([7]), 4);
      await assert.rejects(() => host.readFile('opfs://data/keep', 4), (e) => e.code === rt.IoError);
      await assert.rejects(() => host.deleteFile('opfs://data/keep', 4), (e) => e.code === rt.IoError);
      assert.deepEqual(await host.readFile('opfs://data/keep/inner.txt', 4), new Uint8Array([7]));

      // Every URI that names a directory is an IoError and leaves its contents alone, including
      // roots, trailing slashes, and paths that use a file as a directory.
      for (const dir of ['opfs://data', 'opfs://data/', 'opfs://data/keep/', 'opfs://data/keep/inner.txt/x']) {
        await assert.rejects(() => host.readFile(dir, 5), (e) => e.code === rt.IoError, dir);
        await assert.rejects(() => host.writeFile(dir, new Uint8Array([1]), 5), (e) => e.code === rt.IoError, dir);
        await assert.rejects(() => host.deleteFile(dir, 5), (e) => e.code === rt.IoError, dir);
      }
      assert.deepEqual(await host.readFile('opfs://data/keep/inner.txt', 5), new Uint8Array([7]));

      // Invalid URIs: empty, NUL, backslash, traversal, encoded traversal, malformed %, no root.
      for (const bad of [
        '',
        'opfs://data/bad\0name',
        'opfs://data/a\\b',
        'opfs://data/../secret.txt',
        'opfs://data/%2e%2e/secret.txt',
        'opfs://data/%ZZ',
        'opfs://data//a',
        'opfs://',
      ]) {
        await assert.rejects(() => host.readFile(bad, 5), (e) => e.code === rt.InvalidArg, bad);
        await assert.rejects(
          () => host.writeFile(bad, new Uint8Array([1]), 6),
          (e) => e.code === rt.InvalidArg,
          bad,
        );
        await assert.rejects(() => host.deleteFile(bad, 7), (e) => e.code === rt.InvalidArg, bad);
      }

      await assert.rejects(
        () => host.readFile('/etc/passwd', 8),
        (e) => e.code === rt.Unsupported,
      );
    },
  );

  // PermissionDenied mapping on OPFS failure.
  await withGlobals(
    {
      navigator: {
        storage: {
          getDirectory: async () => {
            throw domError('NotAllowedError', 'denied');
          },
        },
      },
    },
    async () => {
      await assert.rejects(
        () => host.readFile('opfs://data/a.txt', 9),
        (e) => e.code === rt.PermissionDenied,
      );
    },
  );
});

test('Chromium FSA pickFiles, directory I/O, saveFile, AbortError, and cancel(requestId)', async () => {
  const rt = makeRuntime();
  const host = createFilesystemHost(undefined, rt);
  const openCalls = [];
  const dirCalls = [];
  const saveCalls = [];
  const f1 = makeFakeFileHandle('photo 1.png', new Uint8Array([1, 2, 3]));
  const pickedDir = makeFakeDirectoryHandle('project');
  const saveHandle = makeFakeFileHandle('report.csv');

  let abortNext = false;
  let pendingResolve = null;

  await withGlobals(
    {
      showOpenFilePicker: async (opts) => {
        openCalls.push(opts);
        if (abortNext) {
          abortNext = false;
          throw domError('AbortError', 'user cancelled');
        }
        if (opts.multiple === false && openCalls.length === 3) {
          return new Promise((resolve) => {
            pendingResolve = resolve;
          });
        }
        return [f1];
      },
      showDirectoryPicker: async (opts) => {
        dirCalls.push(opts);
        return pickedDir;
      },
      showSaveFilePicker: async (opts) => {
        saveCalls.push(opts);
        if (abortNext) {
          abortNext = false;
          throw domError('AbortError', 'user dismissed');
        }
        return saveHandle;
      },
    },
    async () => {
      const picked = await host.pickFiles(
        {
          title: 'Open Image',
          initialDir: '/mem/Documents',
          filters: [
            { name: 'Images', extensions: ['.png', '*.jpg', 'webp'] },
            { name: 'All', extensions: ['*'] },
          ],
          allowMultiple: true,
          pickDirectories: false,
        },
        10,
      );
      assert.equal(picked.length, 1);
      assert.match(picked[0], /^nv-file:\/\/\d+\/photo%201\.png$/);
      assert.equal(openCalls[0].multiple, true);
      assert.equal(openCalls[0].startIn, 'documents');
      assert.deepEqual(openCalls[0].types, [
        {
          description: 'Images',
          accept: { 'image/png': ['.png'], 'image/jpeg': ['.jpg'], 'image/webp': ['.webp'] },
        },
      ]);

      // Read & write & delete via FSA file handle.
      assert.deepEqual(await host.readFile(picked[0], 11), new Uint8Array([1, 2, 3]));
      await host.writeFile(picked[0], new Uint8Array([9, 8]), 12);
      assert.deepEqual(await host.readFile(picked[0], 13), new Uint8Array([9, 8]));

      // Dismissing the open dialog is an empty selection, as on every native host.
      abortNext = true;
      assert.deepEqual(
        await host.pickFiles(
          { title: null, initialDir: null, filters: [], allowMultiple: false, pickDirectories: false },
          14,
        ),
        [],
      );

      // Programmatic cancel(requestId) rejects in-flight pickFiles.
      const inFlight = host.pickFiles(
        { title: null, initialDir: null, filters: [], allowMultiple: false, pickDirectories: false },
        15,
      );
      host.cancel(15);
      await assert.rejects(() => inFlight, (e) => e.code === rt.Cancelled);
      // A picker that settles after the cancel registers nothing.
      const entries = host.entries.size;
      pendingResolve([makeFakeFileHandle('late.txt')]);
      await new Promise((resolve) => setImmediate(resolve));
      assert.equal(host.entries.size, entries);

      // Pick directory + read/write/delete nested file under it.
      const dirs = await host.pickFiles(
        { title: null, initialDir: 'downloads', filters: [], allowMultiple: false, pickDirectories: true },
        16,
      );
      assert.equal(dirCalls[0].startIn, 'downloads');
      const childUri = `${dirs[0]}/src/main.rs`;
      await host.writeFile(childUri, new TextEncoder().encode('fn main() {}'), 17);
      assert.equal(new TextDecoder().decode(await host.readFile(childUri, 18)), 'fn main() {}');
      await host.deleteFile(childUri, 19);
      await assert.rejects(() => host.readFile(childUri, 20), (e) => e.code === rt.NotFound);

      // Deleting the picked directory itself is refused and leaves its contents intact.
      const keptUri = `${dirs[0]}/kept.txt`;
      await host.writeFile(keptUri, new Uint8Array([5]), 19);
      await assert.rejects(() => host.deleteFile(dirs[0], 19), (e) => e.code === rt.IoError);
      await assert.rejects(
        () => host.deleteFile(`${dirs[0]}/src`, 19),
        (e) => e.code === rt.IoError,
      );
      assert.deepEqual(await host.readFile(keptUri, 19), new Uint8Array([5]));

      // Save file picker + AbortError -> null.
      const savedUri = await host.saveFile(
        {
          title: 'Save',
          defaultName: '../dir/report.csv',
          initialDir: 'documents',
          filters: [{ name: 'CSV', extensions: ['csv'] }],
        },
        21,
      );
      assert.match(savedUri, /^nv-file:\/\/\d+\/report\.csv$/);
      assert.equal(saveCalls[0].suggestedName, 'report.csv');
      assert.equal(saveCalls[0].startIn, 'documents');
      await host.writeFile(savedUri, new TextEncoder().encode('a,b\n1,2'), 22);
      assert.equal(new TextDecoder().decode(saveHandle.getBytes()), 'a,b\n1,2');

      abortNext = true;
      const dismissed = await host.saveFile(
        { title: null, defaultName: null, initialDir: null, filters: [] },
        23,
      );
      assert.equal(dismissed, null);

      // Delete removes FSA handle and entry.
      await host.deleteFile(picked[0], 24);
      assert.equal(f1.isRemoved(), true);
      await assert.rejects(() => host.readFile(picked[0], 25), (e) => e.code === rt.NotFound);
    },
  );
});

test('Firefox/Safari DOM fallback: <input type="file"> and <a download>', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const rt = makeRuntime();
  const host = createFilesystemHost(undefined, rt);
  const doc = makeFakeDocument();
  const createdUrls = [];
  const revokedUrls = [];

  await withGlobals(
    {
      showOpenFilePicker: undefined,
      showDirectoryPicker: undefined,
      showSaveFilePicker: undefined,
      document: doc,
      URL: {
        createObjectURL(blob) {
          const url = `blob:fake-${createdUrls.length + 1}`;
          createdUrls.push({ url, blob });
          return url;
        },
        revokeObjectURL(url) {
          revokedUrls.push(url);
        },
      },
    },
    async () => {
      // 1. Pick files via <input type="file">
      const pickPromise = host.pickFiles(
        {
          title: null,
          initialDir: null,
          filters: [{ name: 'Text', extensions: ['txt', '.md'] }],
          allowMultiple: true,
          pickDirectories: false,
        },
        30,
      );
      const input = doc.created.at(-1);
      assert.equal(input.tagName, 'INPUT');
      assert.equal(input.type, 'file');
      assert.equal(input.multiple, true);
      assert.equal(input.accept, '.txt,.md');
      assert.equal(input.clicked, true);

      const fakeFile = {
        name: 'notes.md',
        async arrayBuffer() {
          return new TextEncoder().encode('# Hello').buffer;
        },
      };
      input.files = [fakeFile];
      input.dispatch('change');

      const uris = await pickPromise;
      assert.equal(uris.length, 1);
      assert.match(uris[0], /^nv-file:\/\/\d+\/notes\.md$/);
      assert.equal(doc.appended.length, 0);
      assert.equal(new TextDecoder().decode(await host.readFile(uris[0], 31)), '# Hello');
      await assert.rejects(
        () => host.writeFile(uris[0], new Uint8Array([1]), 32),
        (e) => e.code === rt.Unsupported,
      );
      // DOM file grant checks: Read -> Granted, ReadWrite -> Unsupported, persist -> Unsupported.
      assert.equal(await host.checkGrant(uris[0], 1, 33), 1);
      assert.equal(await host.checkGrant(uris[0], 2, 34), 4);
      await assert.rejects(() => host.persistGrant(uris[0], 1, 35), (e) => e.code === rt.Unsupported);

      // 2. Directory picker fallback + cancel event.
      const dirPromise = host.pickFiles(
        { title: null, initialDir: null, filters: [], allowMultiple: false, pickDirectories: true },
        36,
      );
      const dirInput = doc.created.at(-1);
      assert.equal(dirInput.webkitdirectory, true);
      dirInput.dispatch('cancel');
      assert.deepEqual(await dirPromise, []);
      assert.equal(doc.appended.length, 0);

      // A picked directory is one URI whose children resolve by relative path, read-only.
      const treePromise = host.pickFiles(
        { title: null, initialDir: null, filters: [], allowMultiple: false, pickDirectories: true },
        36,
      );
      const domFile = (path, text) => ({
        name: path.split('/').at(-1),
        webkitRelativePath: path,
        arrayBuffer: async () => new TextEncoder().encode(text).buffer,
      });
      const treeInput = doc.created.at(-1);
      treeInput.files = [domFile('my proj/a.txt', 'a'), domFile('my proj/src/b c.txt', 'bc')];
      treeInput.dispatch('change');
      const tree = await treePromise;
      assert.equal(tree.length, 1);
      assert.match(tree[0], /^nv-file:\/\/\d+\/my%20proj$/);
      const text = async (uri) => new TextDecoder().decode(await host.readFile(uri, 36));
      assert.equal(await text(`${tree[0]}/a.txt`), 'a');
      assert.equal(await text(`${tree[0]}/src/b%20c.txt`), 'bc');
      await assert.rejects(() => text(`${tree[0]}/src`), (e) => e.code === rt.IoError);
      await assert.rejects(() => text(`${tree[0]}/a.txt/x`), (e) => e.code === rt.IoError);
      await assert.rejects(() => text(tree[0]), (e) => e.code === rt.IoError);
      await assert.rejects(() => text(`${tree[0]}/nope`), (e) => e.code === rt.NotFound);
      await assert.rejects(
        () => host.writeFile(`${tree[0]}/a.txt`, new Uint8Array(), 36),
        (e) => e.code === rt.Unsupported,
      );
      await assert.rejects(() => host.deleteFile(`${tree[0]}/a.txt`, 36), (e) => e.code === rt.Unsupported);
      assert.equal(await host.checkGrant(tree[0], 1, 36), 1);
      assert.equal(await host.checkGrant(tree[0], 2, 36), 4);

      // cancel(requestId) removes the pending input and rejects.
      const cancelled = host.pickFiles(
        { title: null, initialDir: null, filters: [], allowMultiple: false, pickDirectories: false },
        36,
      );
      host.cancel(36);
      await assert.rejects(() => cancelled, (e) => e.code === rt.Cancelled);
      assert.equal(doc.appended.length, 0);

      // Without a user gesture the browser would ignore click() and never settle.
      await withGlobals({ navigator: { userActivation: { isActive: false } } }, async () => {
        await assert.rejects(
          () =>
            host.pickFiles(
              { title: null, initialDir: null, filters: [], allowMultiple: false, pickDirectories: false },
              36,
            ),
          (e) => e.code === rt.PermissionDenied,
        );
        await assert.rejects(
          () => host.saveFile({ title: null, defaultName: null, initialDir: null, filters: [] }, 36),
          (e) => e.code === rt.PermissionDenied,
        );
      });

      // 3. Deferred download via saveFile + writeFile (<a download>).
      const dlUri = await host.saveFile(
        { title: null, defaultName: 'export.json', initialDir: null, filters: [] },
        37,
      );
      assert.match(dlUri, /^nv-download:\/\/\d+\/export\.json$/);
      await assert.rejects(() => host.readFile(dlUri, 38), (e) => e.code === rt.Unsupported);
      await assert.rejects(() => host.persistGrant(dlUri, 2, 39), (e) => e.code === rt.Unsupported);
      assert.equal(await host.checkGrant(dlUri, 1, 40), 4);

      await host.writeFile(dlUri, new TextEncoder().encode('{"ok":true}'), 41);
      const anchor = doc.created.at(-1);
      assert.equal(anchor.tagName, 'A');
      assert.equal(anchor.download, 'export.json');
      assert.equal(anchor.clicked, true);
      assert.equal(createdUrls.length, 1);
      // Safari and Firefox read the blob after the click, so the URL outlives it.
      t.mock.timers.tick(DOWNLOAD_URL_TTL_MS - 1);
      assert.deepEqual(revokedUrls, []);
      t.mock.timers.tick(1);
      assert.deepEqual(revokedUrls, [createdUrls[0].url]);
      assert.equal(await createdUrls[0].blob.text(), '{"ok":true}');
      await assert.rejects(() => host.deleteFile(uris[0], 42), (e) => e.code === rt.Unsupported);

      // The downloaded file belongs to the user; the page cannot remove it.
      await assert.rejects(() => host.deleteFile(dlUri, 42), (e) => e.code === rt.Unsupported);
    },
  );
});

test('cross-origin frames use the DOM fallbacks', async () => {
  const host = createFilesystemHost(undefined, makeRuntime());
  const top = {
    get location() {
      throw domError('SecurityError', 'cross-origin');
    },
  };
  await withGlobals(
    {
      top,
      document: makeFakeDocument(),
      indexedDB: makeFakeIndexedDb(),
      showOpenFilePicker: () => assert.fail('blocked in cross-origin frames'),
      showSaveFilePicker: () => assert.fail('blocked in cross-origin frames'),
    },
    async () => {
      const caps = host.capabilities();
      assert.equal(caps.supportsPickFiles, true);
      assert.equal(caps.supportsSaveInPlace, false);
      assert.equal(caps.supportsPersistableGrants, false);
      const uri = await host.saveFile({ title: null, defaultName: 'a.txt', initialDir: null, filters: [] }, 1);
      assert.match(uri, /^nv-download:/);
    },
  );
});

test('buildFsaTypes only emits suffixes the picker accepts', () => {
  const types = (...extensions) => buildFsaTypes([{ name: 'F', extensions }]);
  assert.deepEqual(types('tar.gz', 'c++'), [
    { description: 'F', accept: { 'application/octet-stream': ['.tar.gz', '.c++'] } },
  ]);
  assert.deepEqual(types('image/*'), [{ description: 'F', accept: { 'image/*': [] } }]);
  // One suffix the browser rejects would throw for the whole call, so the filter is dropped.
  assert.equal(types('png', 'code-workspace'), undefined);
  assert.equal(types('png', 'averyveryverylongext'), undefined);
  assert.equal(types('png', '*'), undefined);
  assert.equal(buildFsaTypes([]), undefined);
});
