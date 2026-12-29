import test from 'node:test';
import assert from 'node:assert/strict';
import { createFontsHost } from './host.js';

test('registers FontFace from bytes and URL, rejects invalid family names, and unregisters cleanly', async () => {
  const loaded = new Set();
  globalThis.FontFace = class {
    constructor(family, source) {
      this.family = family;
      this.source = source;
      this.weight = '400';
      this.style = 'normal';
    }
    async load() { return this; }
  };
  globalThis.document = {
    fonts: {
      add: (f) => loaded.add(f),
      delete: (f) => loaded.delete(f),
      [Symbol.iterator]: () => loaded[Symbol.iterator](),
    },
  };
  const rt = { fail: (c, m) => new Error(`${c}:${m}`), Unsupported: -2, InvalidArg: -4, NotFound: -5, Codec: -7 };
  const host = createFontsHost(undefined, rt);
  assert.deepEqual(host.capabilities(), { registerBytes: true, registerFile: true, unregister: true, systemFamilies: true });

  const reg1 = await host.registerBytes('Studio Sans', new Uint8Array(64));
  assert.equal(reg1.family, 'Studio Sans');
  assert.equal(loaded.size, 1);

  const reg2 = await host.registerFile('Mono', '/assets/mono.woff2');
  assert.equal(reg2.family, 'Mono');
  assert.deepEqual(host.listSystemFamilies(), ['Mono', 'Studio Sans']);
  assert.equal(host.listRegistered().length, 2);

  for (const bad of ["Bad'Font", 'Bad"Font', 'Bad}Font', 'Bad\nFont', 'Bad;Font']) {
    await assert.rejects(() => host.registerBytes(bad, new Uint8Array(64)), /-4/);
  }
  assert.throws(() => host.registerFile('Good', '/bad\nurl.woff2'), /-4/);

  host.unregister(reg1.handle);
  assert.equal(loaded.size, 1);
  assert.throws(() => host.unregister(reg1.handle), /-5/);
  assert.throws(() => host.registerBytes('Tiny', new Uint8Array(4)), /-7/);
  host.dispose();
  assert.equal(loaded.size, 0);
});

test('cancel and dispose prevent in-flight FontFace loads from leaking into document.fonts', async () => {
  const loaded = new Set();
  /** @type {Array<(v: any) => void>} */
  const resolvers = [];
  globalThis.FontFace = class {
    constructor(family, source) {
      this.family = family;
      this.source = source;
      this.weight = '400';
      this.style = 'normal';
    }
    load() {
      return new Promise((resolve) => { resolvers.push(() => resolve(this)); });
    }
  };
  globalThis.document = {
    fonts: {
      add: (f) => loaded.add(f),
      delete: (f) => loaded.delete(f),
      [Symbol.iterator]: () => loaded[Symbol.iterator](),
    },
  };
  const rt = { fail: (c, m) => new Error(`${c}:${m}`), Unsupported: -2, InvalidArg: -4, NotFound: -5, Codec: -7, Cancelled: -10 };
  const host = createFontsHost(undefined, rt);

  const pending1 = host.registerFile('Cancelled Mono', '/assets/mono.woff2', 42);
  host.cancel(42);
  await assert.rejects(() => pending1, /-10/);
  resolvers.shift()?.();
  await Promise.resolve();
  assert.equal(loaded.size, 0);
  assert.equal(host.listRegistered().length, 0);

  const pending2 = host.registerBytes('Disposed Sans', new Uint8Array(64), 43);
  const pendingNoId = host.registerFile('Disposed NoId', '/assets/noid.woff2');
  host.dispose();
  await assert.rejects(() => pending2, /-10/);
  await assert.rejects(() => pendingNoId, /-10/);
  while (resolvers.length) resolvers.shift()?.();
  await Promise.resolve();
  assert.equal(loaded.size, 0);
  assert.equal(host.listRegistered().length, 0);
});

test('sync throw from FontFace.load maps to Codec error and disposed host skips FontFace construction', async () => {
  let constructed = 0;
  const loaded = new Set();
  globalThis.FontFace = class {
    constructor(family, source) {
      constructed++;
      this.family = family;
      this.source = source;
    }
    load() {
      throw new Error('corrupt sfnt table');
    }
  };
  globalThis.document = {
    fonts: {
      add: (f) => loaded.add(f),
      delete: (f) => loaded.delete(f),
      [Symbol.iterator]: () => loaded[Symbol.iterator](),
    },
  };
  const rt = { fail: (c, m) => new Error(`${c}:${m}`), Unsupported: -2, InvalidArg: -4, NotFound: -5, Codec: -7, Cancelled: -10 };
  const host = createFontsHost(undefined, rt);

  await assert.rejects(() => host.registerFile('Broken Mono', '/assets/broken.woff2', 99), /-7:corrupt sfnt table/);
  assert.equal(loaded.size, 0);
  assert.equal(constructed, 1);

  host.dispose();
  await assert.rejects(() => host.registerFile('After Dispose', '/assets/after.woff2'), /-10/);
  assert.equal(constructed, 1);
});

test('honest unsupported when FontFace or document.fonts is unavailable', async () => {
  delete globalThis.FontFace;
  delete globalThis.document;
  const rt = { fail: (c, m) => new Error(`${c}:${m}`), Unsupported: -2 };
  const host = createFontsHost(undefined, rt);
  assert.deepEqual(host.capabilities(), { registerBytes: false, registerFile: false, unregister: false, systemFamilies: false });
  await assert.rejects(() => host.registerFile('Inter', '/inter.woff2'), /-2/);
});
