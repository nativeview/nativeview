import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import initViewTransition from "./view_transition.js";

const __dirname = path.dirname(fileURLToPath(import.meta.url));

function deferred() {
  let resolve, reject;
  const promise = new Promise((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function makeTransition() {
  const ready = deferred();
  const updateCallbackDone = deferred();
  const finished = deferred();
  const types = new Set();
  let skipped = false;
  return {
    vt: {
      types,
      ready: ready.promise,
      updateCallbackDone: updateCallbackDone.promise,
      finished: finished.promise,
      skipTransition() {
        skipped = true;
      },
    },
    ready,
    updateCallbackDone,
    finished,
    wasSkipped: () => skipped,
  };
}

function makeFakeEnv({ reducedMotion = false } = {}) {
  const listeners = new Map();
  const storage = new Map();
  const dataset = {};
  const win = {
    navigation: null,
    matchMedia: (q) => ({ matches: reducedMotion && q.includes("prefers-reduced-motion") }),
    addEventListener(type, fn) {
      const list = listeners.get(type) ?? [];
      list.push(fn);
      listeners.set(type, list);
    },
    dispatch(type, ev) {
      for (const fn of listeners.get(type) ?? []) fn(ev);
    },
  };
  const doc = { documentElement: { dataset } };
  const sessionStorage = {
    getItem: (k) => (storage.has(k) ? storage.get(k) : null),
    setItem: (k, v) => storage.set(k, String(v)),
    removeItem: (k) => storage.delete(k),
  };
  return { win, doc, dataset, sessionStorage };
}

async function flushMicrotasks() {
  for (let i = 0; i < 6; i++) {
    await new Promise((r) => setImmediate(r));
  }
}

async function withFakeGlobals(env, fn) {
  const prev = {
    window: globalThis.window,
    document: globalThis.document,
    sessionStorage: globalThis.sessionStorage,
    location: globalThis.location,
  };
  const rejections = [];
  const onReject = (reason) => rejections.push(reason);
  process.on("unhandledRejection", onReject);
  globalThis.window = env.win;
  globalThis.document = env.doc;
  globalThis.sessionStorage = env.sessionStorage;
  globalThis.location = { href: "https://example.test/b" };
  try {
    await fn(rejections);
  } finally {
    process.off("unhandledRejection", onReject);
    globalThis.window = prev.window;
    globalThis.document = prev.document;
    globalThis.sessionStorage = prev.sessionStorage;
    globalThis.location = prev.location;
  }
}

test("interrupted cross-document double navigation cleans up without unhandledrejection", async () => {
  const env = makeFakeEnv({ reducedMotion: false });
  await withFakeGlobals(env, async (rejections) => {
    initViewTransition();

    // A -> B pagereveal starts transition vt1.
    const t1 = makeTransition();
    env.win.navigation = { activation: { navigationType: "push" } };
    env.win.dispatch("pagereveal", { viewTransition: t1.vt });
    assert.equal(env.dataset.nvVtDir, "forward");
    assert.ok(t1.vt.types.has("forward"));

    // While vt1 is still running on B, a second navigation B -> C starts (pageswap) and cancels vt1.
    const t2 = makeTransition();
    env.win.dispatch("pageswap", {
      activation: { navigationType: "replace", entry: { url: "https://example.test/c" } },
      viewTransition: t2.vt,
    });
    assert.equal(env.dataset.nvVtDir, "replace");

    const abortErr = Object.assign(new Error("Transition was skipped"), { name: "AbortError" });
    t1.ready.reject(abortErr);
    t1.updateCallbackDone.reject(abortErr);
    t1.finished.reject(abortErr);
    await flushMicrotasks();

    assert.equal(rejections.length, 0, `unexpected unhandledRejection: ${rejections}`);
    // Cancelled vt1 cleanup must not clobber active vt2's direction attribute.
    assert.equal(env.dataset.nvVtDir, "replace");

    // Once vt2 finishes (or is also skipped), nvVtDir is cleaned up with zero unhandled rejections.
    t2.ready.reject(abortErr);
    t2.finished.reject(abortErr);
    await flushMicrotasks();

    assert.equal(rejections.length, 0, `unexpected unhandledRejection: ${rejections}`);
    assert.equal(env.dataset.nvVtDir, undefined);
  });
});

test("reduced-motion skipTransition rejection cleans up datasets without unhandledrejection", async () => {
  const env = makeFakeEnv({ reducedMotion: true });
  await withFakeGlobals(env, async (rejections) => {
    initViewTransition();

    const t = makeTransition();
    env.win.navigation = { activation: { navigationType: "push" } };
    env.win.dispatch("pagereveal", { viewTransition: t.vt });
    assert.equal(t.wasSkipped(), true);
    assert.equal(env.dataset.nvVtReduced, "1");
    assert.equal(env.dataset.nvVtDir, undefined);

    const abortErr = Object.assign(new Error("Transition was skipped"), { name: "AbortError" });
    t.ready.reject(abortErr);
    t.finished.reject(abortErr);
    await flushMicrotasks();

    assert.equal(rejections.length, 0, `unexpected unhandledRejection: ${rejections}`);
    assert.equal(env.dataset.nvVtReduced, undefined);
    assert.equal(env.dataset.nvVtDir, undefined);
  });
});

test("no ViewTransition.finished.finally remains in view_transition.js, replay_page.js, or wasm/hooks.rs", () => {
  const files = [
    path.join(__dirname, "view_transition.js"),
    path.join(__dirname, "replay_page.js"),
    path.resolve(__dirname, "../src/wasm/hooks.rs"),
  ];
  for (const file of files) {
    const src = fs.readFileSync(file, "utf8");
    assert.equal(
      /vt\.finished\?\.(?:finally)\??\s*\(/.test(src) || /vt\.finished\.finally\s*\(/.test(src),
      false,
      `${path.basename(file)} must use .then(cleanup, cleanup) instead of .finally(...) on vt.finished`,
    );
  }
});
