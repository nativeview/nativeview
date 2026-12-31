import test from "node:test";
import assert from "node:assert/strict";

import initReplayPage from "./replay_page.js";

function deferred() {
  let resolve, reject;
  const promise = new Promise((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

class FakeEl {
  constructor(tag, attrs = {}, text = "") {
    this.tagName = tag.toUpperCase();
    this.attrs = new Map(Object.entries(attrs));
    this.textContent = text;
    this.children = [];
    this.parent = null;
    this.dataset = {};
    for (const [k, v] of this.attrs) {
      if (k.startsWith("data-")) {
        const camel = k.slice(5).replace(/-([a-z])/g, (_, c) => c.toUpperCase());
        this.dataset[camel] = v;
      }
    }
  }
  get childNodes() {
    return this.children;
  }
  get id() {
    return this.attrs.get("id") ?? "";
  }
  getAttribute(k) {
    return this.attrs.has(k) ? this.attrs.get(k) : null;
  }
  hasAttribute(k) {
    return this.attrs.has(k);
  }
  append(...nodes) {
    for (const n of nodes) {
      if (n.parent) n.remove();
      n.parent = this;
      this.children.push(n);
    }
  }
  replaceChildren(...nodes) {
    for (const c of this.children) c.parent = null;
    this.children = [];
    this.append(...nodes);
  }
  remove() {
    if (!this.parent) return;
    const idx = this.parent.children.indexOf(this);
    if (idx >= 0) this.parent.children.splice(idx, 1);
    this.parent = null;
  }
  matches(sel) {
    return sel.split(",").some((part) => this._matchesSingle(part.trim()));
  }
  _matchesSingle(part) {
    const m = part.match(/^([a-z0-9_-]*)((?:\[[^\]]+\])*)$/i);
    if (!m) return false;
    const [, tag, attrBlock] = m;
    if (tag && tag.toUpperCase() !== this.tagName) return false;
    for (const am of attrBlock.matchAll(/\[([^=\]^]+)(?:(\^?=)"?([^"\]]*)"?)?\]/g)) {
      const [, name, op, val] = am;
      if (!this.attrs.has(name)) return false;
      const actual = this.attrs.get(name);
      if (op === "=" && actual !== val) return false;
      if (op === "^=" && !actual.startsWith(val)) return false;
    }
    return true;
  }
  querySelectorAll(sel) {
    const out = [];
    const walk = (node) => {
      for (const c of node.children) {
        if (c.matches(sel)) out.push(c);
        walk(c);
      }
    };
    walk(this);
    return out;
  }
  querySelector(sel) {
    return this.querySelectorAll(sel)[0] ?? null;
  }
  closest(sel) {
    let cur = this;
    while (cur) {
      if (cur.matches(sel)) return cur;
      cur = cur.parent;
    }
    return null;
  }
  contains(other) {
    let cur = other;
    while (cur) {
      if (cur === this) return true;
      cur = cur.parent;
    }
    return false;
  }
  getRootNode() {
    let cur = this;
    while (cur.parent) cur = cur.parent;
    return cur;
  }
  scrollIntoView() {}
}

function makeFakeDoc({ url, title, headEls = [], bodyEls = [], mountChildren = [] }) {
  const docEl = new FakeEl("html", { lang: "en" });
  const head = new FakeEl("head");
  const body = new FakeEl("body");
  const mount = new FakeEl("div", { id: "app" });
  head.append(...headEls);
  mount.append(...mountChildren);
  body.append(mount, ...bodyEls);
  docEl.append(head, body);
  return {
    url,
    title,
    documentElement: docEl,
    head,
    body,
    mount,
    __nvHost: {},
    getElementById(id) {
      return id === "app" ? mount : null;
    },
    querySelectorAll(sel) {
      return docEl.querySelectorAll(sel);
    },
    querySelector(sel) {
      return docEl.querySelector(sel);
    },
  };
}

async function withHarness(pages, opts, fn) {
  const initial = typeof pages["/"] === "function" ? pages["/"]() : pages["/"];
  const doc = makeFakeDoc(initial);
  const listeners = { mount: new Map(), win: new Map() };
  const addListener = (map) => (t, f) => {
    const list = map.get(t) ?? [];
    list.push(f);
    map.set(t, list);
  };
  const removeListener = (map) => (t, f) => {
    const list = map.get(t) ?? [];
    map.set(t, list.filter((x) => x !== f));
  };
  doc.mount.addEventListener = addListener(listeners.mount);
  doc.mount.removeEventListener = removeListener(listeners.mount);

  const historyCalls = [];
  const navigatedEvents = [];
  const loc = {
    href: "https://example.test/",
    origin: "https://example.test",
    pathname: "/",
    search: "",
    hash: "",
    assign(href) {
      this.hardAssigned = href;
    },
  };
  const win = {
    matchMedia: () => ({ matches: opts.reducedMotion ?? false }),
    addEventListener: addListener(listeners.win),
    removeEventListener: removeListener(listeners.win),
    dispatchEvent(ev) {
      navigatedEvents.push(ev);
    },
    scrollTo() {},
  };
  const history = {
    pushState(_state, _title, nextUrl) {
      historyCalls.push({
        url: nextUrl,
        navPending: Boolean(doc.__nvHost?.nav?.app),
        mountHtml: doc.mount.children.map((c) => c.textContent).join("|"),
      });
      const u = new URL(nextUrl, loc.origin);
      loc.href = u.href;
      loc.pathname = u.pathname;
      loc.search = u.search;
      loc.hash = u.hash;
    },
  };

  if (opts.startViewTransition) {
    doc.startViewTransition = opts.startViewTransition;
  }
  if (opts.visibilityState !== undefined) {
    doc.visibilityState = opts.visibilityState;
  }

  const prev = {
    window: globalThis.window,
    document: globalThis.document,
    location: globalThis.location,
    history: globalThis.history,
    fetch: globalThis.fetch,
    DOMParser: globalThis.DOMParser,
    CustomEvent: globalThis.CustomEvent,
  };

  const parsedMap = new Map();
  globalThis.window = win;
  globalThis.document = doc;
  globalThis.location = loc;
  globalThis.history = history;
  globalThis.CustomEvent = class CustomEvent {
    constructor(type, init) {
      this.type = type;
      this.detail = init?.detail;
    }
  };
  globalThis.DOMParser = class DOMParser {
    parseFromString(token) {
      return parsedMap.get(token);
    }
  };
  globalThis.fetch = async (href, { signal }) => {
    const u = new URL(href);
    const factory = pages[u.pathname];
    if (opts.onFetch) {
      await opts.onFetch(u.pathname, signal);
    }
    if (!factory) {
      return { ok: false, status: 404, url: u.href, headers: new Headers({ "content-type": "text/html" }) };
    }
    const token = `DOC:${u.pathname}:${Math.random()}`;
    parsedMap.set(token, makeFakeDoc(typeof factory === "function" ? factory() : factory));
    return {
      ok: true,
      status: 200,
      url: u.href,
      headers: new Headers({ "content-type": "text/html; charset=utf-8" }),
      async text() {
        if (opts.onText) return opts.onText(u.pathname);
        return token;
      },
    };
  };

  initReplayPage("app", "Escape");

  const clickLink = (href) => {
    const a = new FakeEl("a", { href });
    doc.mount.append(a);
    let prevented = false;
    const ev = {
      target: a,
      button: 0,
      metaKey: false,
      ctrlKey: false,
      shiftKey: false,
      altKey: false,
      composedPath: () => [a, doc.mount],
      preventDefault() {
        prevented = true;
      },
    };
    for (const fn of listeners.mount.get("click") ?? []) fn(ev);
    return { prevented };
  };

  const firePopState = (pathname) => {
    loc.pathname = pathname;
    loc.search = "";
    loc.hash = "";
    loc.href = loc.origin + pathname;
    for (const fn of listeners.win.get("popstate") ?? []) fn({});
  };

  try {
    await fn({ doc, loc, historyCalls, navigatedEvents, clickLink, firePopState });
  } finally {
    globalThis.window = prev.window;
    globalThis.document = prev.document;
    globalThis.location = prev.location;
    globalThis.history = prev.history;
    globalThis.fetch = prev.fetch;
    globalThis.DOMParser = prev.DOMParser;
    globalThis.CustomEvent = prev.CustomEvent;
  }
}

test("swaps script[data-nv-chunks] and meta[name^=nv-] across custom, split docs, and prose routes + popstate", async () => {
  const pages = {
    "/": () => ({
      title: "Home",
      headEls: [
        new FakeEl("script", { "data-nv-chunks": "" }, '(document.__nvHost??={})._initialChunks=["docs_landing"];'),
      ],
      mountChildren: [new FakeEl("h1", {}, "Home")],
    }),
    "/docs/modules/": () => ({
      title: "Modules",
      headEls: [
        new FakeEl("meta", { name: "nv-page", content: "/pages/modules.abc.nv-page" }),
        new FakeEl("meta", { name: "nv-api", content: "/api-manifest.nv-api" }),
        new FakeEl("script", { "data-nv-chunks": "" }, '(document.__nvHost??={})._initialChunks=["pg_bento"];'),
      ],
      mountChildren: [new FakeEl("h1", {}, "Modules")],
    }),
    "/docs/guides/quickstart/": () => ({
      title: "Quickstart",
      headEls: [
        new FakeEl("meta", { name: "nv-page", content: "/pages/quickstart.def.nv-page" }),
      ],
      mountChildren: [new FakeEl("h1", {}, "Quickstart")],
    }),
  };

  await withHarness(pages, {}, async ({ doc, clickLink, firePopState }) => {
    doc.__nvHost._initialChunks = ["docs_landing"];

    // 1. Custom route (/) -> split docs route (/docs/modules/).
    assert.equal(clickLink("/docs/modules/").prevented, true);
    await doc.__nvHost.nav.app;
    assert.deepEqual(doc.__nvHost._initialChunks, ["pg_bento"]);
    assert.equal(doc.head.querySelector('meta[name="nv-page"]')?.getAttribute("content"), "/pages/modules.abc.nv-page");
    assert.equal(doc.head.querySelector('meta[name="nv-api"]')?.getAttribute("content"), "/api-manifest.nv-api");
    assert.equal(doc.mount.children[0].textContent, "Modules");

    // 2. Split docs route -> unchunked prose route resets _initialChunks to [] and removes stale nv-api meta.
    assert.equal(clickLink("/docs/guides/quickstart/").prevented, true);
    await doc.__nvHost.nav.app;
    assert.deepEqual(doc.__nvHost._initialChunks, []);
    assert.equal(doc.head.querySelector('meta[name="nv-page"]')?.getAttribute("content"), "/pages/quickstart.def.nv-page");
    assert.equal(doc.head.querySelector('meta[name="nv-api"]'), null);

    // 3. Back (popstate) to / restores docs_landing chunk and clears nv-page meta.
    firePopState("/");
    await doc.__nvHost.nav.app;
    assert.deepEqual(doc.__nvHost._initialChunks, ["docs_landing"]);
    assert.equal(doc.head.querySelector('meta[name="nv-page"]'), null);
    assert.equal(doc.mount.children[0].textContent, "Home");
  });
});

test("startViewTransition awaits updateCallbackDone before pushState/nav completion and aborts stale swap on rapid double-click", async () => {
  const vtGates = [];
  const startViewTransition = (cb) => {
    const updateDone = deferred();
    const ready = deferred();
    const finished = deferred();
    const vt = {
      types: new Set(),
      ready: ready.promise,
      updateCallbackDone: updateDone.promise,
      finished: finished.promise,
    };
    vtGates.push({
      vt,
      runCallback() {
        cb();
        updateDone.resolve();
      },
      rejectUpdate(err) {
        updateDone.reject(err);
      },
      finish() {
        ready.resolve();
        finished.resolve();
      },
    });
    return vt;
  };

  const pages = {
    "/": () => ({ title: "Home", mountChildren: [new FakeEl("h1", {}, "Home")] }),
    "/docs/modules/": () => ({
      title: "Modules",
      headEls: [new FakeEl("script", { "data-nv-chunks": "" }, '(document.__nvHost??={})._initialChunks=["pg_bento"];')],
      mountChildren: [new FakeEl("h1", {}, "Modules")],
    }),
    "/docs/modules/motion/": () => ({
      title: "Motion",
      headEls: [new FakeEl("script", { "data-nv-chunks": "" }, '(document.__nvHost??={})._initialChunks=["pg_motion_stage"];')],
      mountChildren: [new FakeEl("h1", {}, "Motion")],
    }),
  };

  await withHarness(pages, { startViewTransition }, async ({ doc, historyCalls, clickLink }) => {
    // Click 1 -> /docs/modules/: fetch completes and enters startViewTransition, but callback hasn't run yet.
    clickLink("/docs/modules/");
    const nav1 = doc.__nvHost.nav.app;
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(vtGates.length, 1);
    assert.equal(historyCalls.length, 0, "pushState must wait for updateCallbackDone");
    assert.equal(doc.__nvHost.nav.app, nav1, "nav.app must stay pending until swap runs");

    // Rapid Click 2 -> /docs/modules/motion/ supersedes Click 1 before Click 1's VT callback runs!
    clickLink("/docs/modules/motion/");
    const nav2 = doc.__nvHost.nav.app;
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(vtGates.length, 2);

    // Even if the browser invokes the superseded Click 1 callback now, it MUST be ignored (no DOM clobber!).
    vtGates[0].runCallback();
    vtGates[0].finish();
    await nav1;
    assert.equal(doc.mount.children[0].textContent, "Home", "aborted VT callback must not touch DOM");
    assert.equal(historyCalls.length, 0, "aborted nav must not call pushState");
    assert.equal(doc.documentElement.dataset.nvVtDir, "forward", "cancelled vt1 finish must not clear active vt2 direction");

    // Click 2's VT callback runs -> DOM swaps BEFORE pushState and nav2 resolves!
    vtGates[1].runCallback();
    await nav2;
    assert.equal(historyCalls.length, 1);
    assert.equal(historyCalls[0].url, "/docs/modules/motion/");
    assert.equal(historyCalls[0].mountHtml, "Motion", "DOM must already be swapped when pushState runs");
    assert.deepEqual(doc.__nvHost._initialChunks, ["pg_motion_stage"]);

    vtGates[1].finish();
    await new Promise((r) => setTimeout(r, 5));
    assert.equal(doc.documentElement.dataset.nvVtDir, undefined);
  });
});

test("startViewTransition sync throw, hidden tab, missing vt.finished, res.text() rejection, and bracketed host chunks", async () => {
  const pages = {
    "/": () => ({ title: "Home", mountChildren: [new FakeEl("h1", {}, "Home")] }),
    "/docs/modules/": () => ({
      title: "Modules",
      headEls: [
        new FakeEl(
          "script",
          { "data-nv-chunks": "" },
          'window["__nvHost"]._initialChunks=["pg_bento"];',
        ),
      ],
      mountChildren: [new FakeEl("h1", {}, "Modules")],
    }),
  };

  // 1. Sync throw from startViewTransition cleans nvVtDir and falls back to applySwap(),
  //    and parses bracketed `window["__nvHost"]._initialChunks=["pg_bento"]` cleanly.
  await withHarness(
    pages,
    {
      startViewTransition() {
        throw new Error("sync VT failure");
      },
    },
    async ({ doc, clickLink }) => {
      clickLink("/docs/modules/");
      await doc.__nvHost.nav.app;
      assert.equal(doc.documentElement.dataset.nvVtDir, undefined);
      assert.equal(doc.mount.children[0].textContent, "Modules");
      assert.deepEqual(doc.__nvHost._initialChunks, ["pg_bento"]);
    },
  );

  // 2. Hidden tab skips startViewTransition completely and swaps directly.
  let vtCalledWhileHidden = false;
  await withHarness(
    pages,
    {
      visibilityState: "hidden",
      startViewTransition(cb) {
        vtCalledWhileHidden = true;
        cb();
        return {};
      },
    },
    async ({ doc, clickLink }) => {
      clickLink("/docs/modules/");
      await doc.__nvHost.nav.app;
      assert.equal(vtCalledWhileHidden, false);
      assert.equal(doc.documentElement.dataset.nvVtDir, undefined);
      assert.equal(doc.mount.children[0].textContent, "Modules");
    },
  );

  // 3. Polyfill/stub without vt.finished cleans nvVtDir after updateCallbackDone.
  await withHarness(
    pages,
    {
      startViewTransition(cb) {
        cb();
        return { updateCallbackDone: Promise.resolve() };
      },
    },
    async ({ doc, clickLink }) => {
      clickLink("/docs/modules/");
      await doc.__nvHost.nav.app;
      assert.equal(doc.documentElement.dataset.nvVtDir, undefined);
      assert.equal(doc.mount.children[0].textContent, "Modules");
    },
  );

  // 4. Mid-stream res.text() rejection falls back to hard nav and NEVER rejects nav.app.
  await withHarness(
    pages,
    {
      onText() {
        return Promise.reject(new Error("stream reset"));
      },
    },
    async ({ doc, loc, clickLink }) => {
      clickLink("/docs/modules/");
      await doc.__nvHost.nav.app;
      assert.equal(loc.hardAssigned, "https://example.test/docs/modules/");
      assert.equal(doc.__nvHost.nav.app, undefined);
    },
  );
});
