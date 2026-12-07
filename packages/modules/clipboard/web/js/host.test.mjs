import test from 'node:test';
import assert from 'node:assert/strict';

import { createClipboardHost } from './host.js';

const SAMPLE_PNG = new Uint8Array([
  0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a,
  0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
]);

function makeRuntime() {
  return {
    Ok: 0,
    Unsupported: -1,
    PermissionDenied: -2,
    InvalidArg: -3,
    NotFound: -4,
    Cancelled: -5,
    IoError: -6,
    InternalError: -7,
    Codec: -8,
    fail(code, message) {
      const err = new Error(message);
      err.code = code;
      return err;
    },
    fromDomError(err, fallback) {
      if (err && typeof err === 'object' && 'code' in err) return err;
      const name = err && typeof err === 'object' && 'name' in err ? String(err.name) : '';
      const code = name === 'NotAllowedError' ? -2 : fallback;
      return this.fail(code, String(err));
    },
  };
}

test('WebClipboardHost PNG sync/async roundtrip, PermissionDenied, paste FileList, and Unsupported writeFiles', async () => {
  const prevNavigator = globalThis.navigator;
  const prevClipboardItem = globalThis.ClipboardItem;
  let storedItems = [];
  let denyNextRead = false;

  class MockClipboardItem {
    constructor(map) {
      this.map = map;
      this.types = Object.keys(map);
    }
    async getType(type) {
      return this.map[type];
    }
  }

  globalThis.ClipboardItem = MockClipboardItem;
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    value: {
      clipboard: {
        async write(items) {
          storedItems = items;
        },
        async read() {
          if (denyNextRead) {
            const err = new Error('denied');
            err.name = 'NotAllowedError';
            throw err;
          }
          return storedItems;
        },
        async writeText() {},
        async readText() { return ''; },
      },
    },
  });

  try {
    const rt = makeRuntime();
    const host = createClipboardHost({}, rt);

    assert.equal(host.hasFormat(4), false);
    assert.equal(host.readImagePng(), null);

    // Sync PNG write + read + format check.
    host.writeImagePng(SAMPLE_PNG);
    assert.equal(host.hasFormat(4), true);
    assert.equal(host.hasFormat(1), false);
    assert.deepEqual(host.readImagePng(), SAMPLE_PNG);

    // Async PNG write + read via navigator.clipboard.write/read.
    const png2 = new Uint8Array([...SAMPLE_PNG, 0x01, 0x02]);
    await host.writeImagePngAsync(png2, 1);
    const readBack = await host.readImagePngAsync(2);
    assert.deepEqual(readBack, png2);

    // PermissionDenied propagates on readImagePngAsync.
    denyNextRead = true;
    await assert.rejects(
      () => host.readImagePngAsync(3),
      (err) => err && err.code === rt.PermissionDenied,
    );
    denyNextRead = false;

    // Paste DataTransfer.files populates shadowFiles and clears stale shadowPng.
    assert.equal(host.hasFormat(5), false);
    assert.equal(host.readFiles(), null);
    host.captureDataTransfer({
      getData: () => '',
      files: [{ name: 'photo.png' }, { name: 'notes.txt' }],
    });
    assert.equal(host.hasFormat(5), true);
    assert.equal(host.hasFormat(4), false);
    assert.equal(host.readImagePng(), null);
    assert.deepEqual(host.readFiles(), ['photo.png', 'notes.txt']);
    assert.deepEqual(await host.readFilesAsync(4), ['photo.png', 'notes.txt']);

    // Text-only captureDataTransfer clears stale shadowFiles.
    host.captureDataTransfer({
      getData: (t) => (t === 'text/plain' ? 'copied text' : ''),
      files: [],
    });
    assert.equal(host.hasFormat(1), true);
    assert.equal(host.hasFormat(5), false);
    assert.equal(host.readFiles(), null);

    // Invalid PNG signature from navigator.clipboard.read() rejects with Codec (never returns stale shadow).
    host.writeImagePng(SAMPLE_PNG);
    storedItems = [new MockClipboardItem({ 'image/png': new Blob([new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8])]) })];
    await assert.rejects(
      () => host.readImagePngAsync(6),
      (err) => err && err.code === rt.Codec,
    );

    // Oversized PNG blob (>64 MiB) rejects with Codec BEFORE arrayBuffer().
    let arrayBufferCalled = false;
    storedItems = [new MockClipboardItem({
      'image/png': {
        size: 64 * 1024 * 1024 + 1,
        async arrayBuffer() {
          arrayBufferCalled = true;
          return new ArrayBuffer(0);
        },
      },
    })];
    await assert.rejects(
      () => host.readImagePngAsync(7),
      (err) => err && err.code === rt.Codec,
    );
    assert.equal(arrayBufferCalled, false);

    // Succeeding api.read() with no image/png clears stale shadowPng.
    storedItems = [];
    assert.equal(await host.readImagePngAsync(8), null);
    assert.equal(host.hasFormat(4), false);
    assert.equal(host.readImagePng(), null);

    // Browser cannot write OS file lists -> honest Unsupported.
    assert.throws(
      () => host.writeFiles(['/tmp/a.txt']),
      (err) => err && err.code === rt.Unsupported,
    );
    await assert.rejects(
      () => host.writeFilesAsync(['/tmp/a.txt'], 5),
      (err) => err && err.code === rt.Unsupported,
    );

    // clear() clears PNG and file list shadow state.
    host.clear();
    assert.equal(host.hasFormat(4), false);
    assert.equal(host.hasFormat(5), false);
    assert.equal(host.readImagePng(), null);
    assert.equal(host.readFiles(), null);
  } finally {
    globalThis.ClipboardItem = prevClipboardItem;
    Object.defineProperty(globalThis, 'navigator', {
      configurable: true,
      value: prevNavigator,
    });
  }
});
