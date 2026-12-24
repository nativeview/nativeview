#!/usr/bin/env node
/**
 * The workspace in headless Chrome with trusted CDP input: what the address does and what stays
 * mounted, the browser's own Back, Forward, reload, middle click and "leave page?" included.
 *
 *   node packages/framework/router/example/web/e2e.mjs [<screenshot-dir>]
 *
 * Build `web/pkg` first, see the README.
 */

import assert from "node:assert/strict";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";

import {
  MIME_TYPES,
  connectFirstPage,
  evalJs,
  findChromeBinary,
  launchHeadlessChrome,
  stopChrome,
} from "../../../../../hosts/web-shell/e2e/cdp.mjs";

const webDir = path.dirname(fileURLToPath(import.meta.url));
const shots = process.argv[2];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Serves the app for every address below `/app`, as a real deployment does. */
function serve() {
  const server = http.createServer((req, res) => {
    const { pathname } = new URL(req.url, "http://x");
    const file = pathname.startsWith("/app/pkg/")
      ? path.join(webDir, path.posix.normalize(pathname.slice("/app".length)))
      : path.join(webDir, "index.html");
    fs.readFile(file, (err, data) => {
      res.writeHead(err ? 404 : 200, { "Content-Type": MIME_TYPES[path.extname(file)] ?? "text/plain", "Cache-Control": "no-store" });
      res.end(data);
    });
  });
  return new Promise((r) => server.listen(0, "127.0.0.1", () => r({ server, origin: `http://127.0.0.1:${server.address().port}` })));
}

class Page {
  constructor(cdp, origin) {
    Object.assign(this, { cdp, origin, errors: [], dialogs: [] });
    cdp.on("Runtime.exceptionThrown", (p) => this.errors.push(p.exceptionDetails.exception?.description ?? p.exceptionDetails.text));
    cdp.on("Runtime.consoleAPICalled", (p) => {
      if (p.type === "error" || p.type === "warning") this.errors.push(p.args.map((a) => a.value ?? a.description).join(" "));
    });
    cdp.on("Log.entryAdded", ({ entry }) => {
      if (entry.level === "error" || /history|throttl/i.test(entry.text)) this.errors.push(entry.text);
    });
    cdp.on("Page.javascriptDialogOpening", (d) => {
      this.dialogs.push(d.type);
      cdp.send("Page.handleJavaScriptDialog", { accept: this.leaves ?? true });
    });
  }
  async start() {
    for (const domain of ["Page", "Runtime", "Log", "Accessibility"]) await this.cdp.send(`${domain}.enable`);
    await this.cdp.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    await this.cdp.send("Emulation.setDeviceMetricsOverride", { width: 1100, height: 760, deviceScaleFactor: 1, mobile: false });
  }
  js(source) {
    return evalJs(this.cdp, source);
  }
  async until(what, source, ms = 8000) {
    const end = Date.now() + ms;
    for (;;) {
      if (await this.js(`!!(${source})`).catch(() => false)) return;
      if (Date.now() > end) {
        const seen = await this.js("location.href + '\\n' + document.body.innerText.slice(0, 600)");
        throw new Error(`waited for ${what}\n${seen}\n${[...new Set(this.errors)].join("\n")}`);
      }
      await sleep(20);
    }
  }
  async open(address) {
    await this.cdp.send("Page.navigate", { url: this.origin + address });
    await this.until("the app", `window.__workspace && ${el("bar")}`);
  }
  async reload() {
    await this.js("window.__old = true");
    await this.cdp.send("Page.reload");
    await this.until("the reloaded app", `!window.__old && window.__workspace && ${el("bar")}`);
  }
  address() {
    return this.js("location.pathname + location.search + location.hash");
  }
  text(id) {
    return this.js(`${el(id)}?.textContent ?? null`);
  }
  built() {
    return this.js("Array.from(window.__workspace.builtViews())");
  }
  async point(id) {
    return JSON.parse(await this.js(`(() => { const e = ${el(id)}; e.scrollIntoView({ block: "nearest" });
      const r = e.getBoundingClientRect(); return JSON.stringify([r.left + r.width / 2, r.top + r.height / 2]); })()`));
  }
  async click(id, extra = {}) {
    const [x, y] = await this.point(id);
    const event = { x, y, button: "left", clickCount: 1, ...extra };
    await this.cdp.send("Input.dispatchMouseEvent", { ...event, type: "mousePressed" });
    await this.cdp.send("Input.dispatchMouseEvent", { ...event, type: "mouseReleased" });
  }
  type(text) {
    return this.cdp.send("Input.insertText", { text });
  }
  async shot(name) {
    if (!shots) return;
    const { data } = await this.cdp.send("Page.captureScreenshot", { format: "png" });
    fs.writeFileSync(path.join(shots, name), Buffer.from(data, "base64"));
  }
  /** Fails on anything the browser complained about, e.g. dropped history calls. */
  quiet() {
    assert.deepEqual(this.errors, []);
  }
}

const el = (id) => `document.querySelector('[data-testid=${JSON.stringify(id)}]')`;
const field = (id) => `(${el(id)}.matches("input,textarea") ? ${el(id)} : ${el(id)}.querySelector("input,textarea"))`;
const DOCS = "/app/projects/1/documents";
/** Writes a note without saving it. */
async function draft(page) {
  await page.click("notes-input");
  await page.type("draft");
  await page.until("dirty", `!${el("notes-save")}.disabled`);
}
const loaded = (page) => page.until("the documents", el("row-Document 1"));

const tests = {
  async "a deep address opens its place, special characters included"(page) {
    for (const [query, title] of [
      ["doc=a%2Fb%20%231&tab=notes", "a/b #1"],
      ["doc=100%25%20ready%3F&tab=notes", "100% ready?"],
      ["doc=%C3%9Cberblick%20%E6%97%A5%E6%9C%AC&tab=notes", "Überblick 日本"],
    ]) {
      await page.open(`${DOCS}?${query}`);
      assert.equal(await page.text("pane-title"), title);
      assert.ok(await page.js(`!!${el("notes")}`));
      assert.equal(await page.address(), `${DOCS}?${query}`, "opening rewrites nothing");
    }
    await loaded(page);
    for (const name of ["Plan & budget", "100% ready?", "a/b #1", "Überblick 日本"]) {
      await page.click(`row-${name}`);
      await page.until(name, `${el("pane-title")}.textContent === ${JSON.stringify(name)}`);
      await page.reload();
      assert.equal(await page.text("pane-title"), name, "after a reload");
      await loaded(page);
    }
  },

  async "a selection keeps text, focus and every view"(page) {
    await page.open(DOCS);
    await loaded(page);
    await page.click("frame-input");
    await page.type("hello");
    await page.js(`window.__field = ${field("frame-input")}; window.__list = ${el("list")}; __list.scrollTop = 640`);
    const before = await page.built();
    const entries = await page.js("history.length");
    await page.js(`${el("row-Document 30")}.click()`);
    await page.until("the selection", `${el("pane-title")}.textContent === "Document 30"`);
    assert.deepEqual(await page.built(), before, "nothing was built");
    assert.ok(await page.js(`__field === ${field("frame-input")} && __field === document.activeElement && __field.value === "hello"`));
    assert.ok(await page.js(`__list === ${el("list")} && __list.scrollTop === 640`));
    assert.equal(await page.js("history.length"), entries);
    assert.equal(await page.address(), `${DOCS}?doc=Document%2030`);
    await page.type(" world");
    assert.equal(await page.js("__field.value"), "hello world");
  },

  async "500 selections in a burst stay below the limit of the browser"(page) {
    await page.open(DOCS);
    await loaded(page);
    const entries = await page.js("history.length");
    const before = await page.built();
    const result = JSON.parse(await page.js(`(async () => {
      const calls = [];
      const real = history.replaceState;
      history.replaceState = function (...a) { calls.push(performance.now()); return real.apply(this, a); };
      const start = performance.now();
      for (let n = 1; n <= 500; n++) {
        document.querySelector('[data-testid="row-Document ' + n + '"]').click();
        if (n % 5 === 0) await new Promise(requestAnimationFrame);
      }
      const took = performance.now() - start;
      await new Promise((r) => setTimeout(r, 900));
      history.replaceState = real;
      return JSON.stringify({ calls: calls.length, took });
    })()`));
    console.log(`      ${result.calls} replaceState calls for 500 selections in ${Math.round(result.took)} ms`);
    assert.ok(result.calls <= 32 + result.took / 450, `${result.calls} calls`);
    assert.equal(await page.address(), `${DOCS}?doc=Document%20500`);
    assert.equal(await page.text("pane-title"), "Document 500");
    assert.equal(await page.js("history.length"), entries);
    assert.deepEqual(await page.built(), before);
  },

  async "back and forward walk through views and selections"(page) {
    await page.open("/app/");
    await page.click("nav-p1");
    await loaded(page);
    await page.click("row-Document 2");
    await page.click("tab-notes");
    await page.until("notes", el("notes"));
    await page.click("row-Document 4");
    await page.until("document 4", `${el("pane-title")}.textContent === "Document 4"`);
    await page.click("page-overview");
    await page.until("overview", el("overview"));
    const [shell, frame] = await page.built();

    const steps = [
      ["back", `${DOCS}?doc=Document%204&tab=notes`, "notes"],
      ["back", `${DOCS}?doc=Document%202`, "details"],
      ["back", "/app/", "home"],
      ["forward", `${DOCS}?doc=Document%202`, "details"],
      ["forward", `${DOCS}?doc=Document%204&tab=notes`, "notes"],
      ["forward", "/app/projects/1", "overview"],
    ];
    for (const [way, address, id] of steps) {
      await page.js(`history.${way}()`);
      await page.until(`${way} to ${address}`, `location.pathname + location.search === ${JSON.stringify(address)} && ${el(id)}`);
    }
    const now = await page.built();
    assert.equal(now[0], shell, "the shell was never built again");
    assert.equal(now[1], frame + 1, "the project once, after Home");
  },

  async "the frame stays between pages and is new for another project"(page) {
    await page.open(DOCS);
    await page.click("frame-input");
    await page.type("kept");
    await page.click("page-overview");
    await page.until("overview", el("overview"));
    assert.equal(await page.js(`${field("frame-input")}.value`), "kept");
    await page.click("nav-p2");
    await page.until("project 2", `${el("project-title")}.textContent === "Project 2"`);
    assert.equal(await page.js(`${field("frame-input")}.value`), "");
    await page.open("/app/projects/1/no/such/page");
    assert.match(await page.text("page-not-found"), /no\/such\/page/);
    assert.equal(await page.text("project-title"), "Project 1", "the frame is there");
    await page.open("/app/nowhere%");
    assert.match(await page.text("app-not-found"), /nowhere%/);
  },

  async "links are links"(page, chrome) {
    await page.open(`${DOCS}?tab=notes`);
    const link = JSON.parse(await page.js(`(() => { const a = ${el("nav-p2")}; return JSON.stringify([a.tagName, a.getAttribute("href"), a.href]); })()`));
    assert.deepEqual(link, ["A", "/app/projects/2/documents", `${page.origin}/app/projects/2/documents`]);
    const { nodes } = await page.cdp.send("Accessibility.getFullAXTree");
    const ax = nodes.filter((n) => n.role?.value === "link").map((n) => n.name.value);
    assert.deepEqual(ax, ["Home", "Project 1", "Project 2", "Overview", "Documents"]);
    assert.equal(await page.js(`${el("nav-p1")}.getAttribute("aria-current")`), "page");

    const pages = async () => (await (await fetch(`http://127.0.0.1:${chrome.debugPort}/json`)).json()).filter((t) => t.type === "page").map((t) => t.url);
    const before = await page.address();
    const modifier = process.platform === "darwin" ? 4 : 2;
    for (const [how, extra] of [["middle click", { button: "middle" }], ["Cmd/Ctrl click", { modifiers: modifier }]]) {
      const count = (await pages()).length;
      await page.click("nav-p2", extra);
      const end = Date.now() + 5000;
      while ((await pages()).length === count) {
        assert.ok(Date.now() < end, `${how} opens a tab`);
        await sleep(50);
      }
      assert.ok((await pages()).includes(`${page.origin}/app/projects/2/documents`), how);
      assert.equal(await page.address(), before, `${how} leaves this page alone`);
    }
    await page.js("window.__same = true");
    await page.click("nav-p2");
    await page.until("project 2", `${el("project-title")}.textContent === "Project 2"`);
    assert.ok(await page.js("window.__same"), "a plain click does not load a page");
  },

  async "back restores the offsets, also of data that loads later"(page) {
    await page.open(DOCS);
    await loaded(page);
    await page.click("row-Document 3");
    await page.js(`${el("list")}.scrollTop = 9000; ${el("details")}.scrollTop = 700`);
    await sleep(100);
    await page.click("tab-notes");
    await page.until("notes", el("notes"));
    await page.js(`${el("list")}.scrollTop = 200`);
    await sleep(100);
    await page.js("history.back()");
    await page.until("details", el("details"));
    await page.until("both offsets", `${el("list")}.scrollTop === 9000 && ${el("details")}.scrollTop === 700`);

    await page.click("page-overview");
    await page.until("overview", el("overview"));
    await page.js("history.back()");
    await page.until("loading", el("loading"));
    assert.equal(await page.js(`${el("list")}.scrollTop`), 0, "nothing to scroll yet");
    await loaded(page);
    await page.until("the offset", `${el("list")}.scrollTop === 9000 && ${el("details")}.scrollTop === 700`);

    await page.reload();
    await loaded(page);
    await page.until("the offset after a reload", `${el("list")}.scrollTop === 9000`);

    // Whoever scrolls while the data loads is not pulled away.
    await page.click("page-overview");
    await page.until("overview", el("overview"));
    await page.js("history.back()");
    await loaded(page);
    await page.until("the offset", `${el("list")}.scrollTop === 9000`);
    await page.js(`${el("list")}.scrollTop = 50`);
    await sleep(300);
    assert.equal(await page.js(`${el("list")}.scrollTop`), 50);
  },

  async "after a reload the earlier entries still work"(page) {
    await page.open("/app/");
    await page.click("nav-p1");
    await loaded(page);
    await page.click("row-Document 5");
    await page.click("tab-notes");
    await page.until("notes", el("notes"));
    await page.reload();
    const walk = [["back", `${DOCS}?doc=Document%205`, "details"], ["back", "/app/", "home"], ["forward", `${DOCS}?doc=Document%205`, "details"], ["forward", `${DOCS}?doc=Document%205&tab=notes`, "notes"]];
    for (const [way, address, id] of walk) {
      await page.js(`history.${way}()`);
      await page.until(`${way} to ${address}`, `location.pathname + location.search === ${JSON.stringify(address)} && ${el(id)}`);
    }
  },

  async "unsaved notes hold up links, Back and closing the window"(page) {
    await page.open("/app/");
    await page.click("nav-p1");
    await loaded(page);
    await page.click("tab-notes");
    await page.until("notes", el("notes"));
    const here = await page.address();
    await page.click("notes-input");
    await page.type("draft");
    await page.until("dirty", `!${el("notes-save")}.disabled`);
    const asked = `${el("leave-discard")} && ${el("leave-discard")}.getBoundingClientRect().width > 0`;

    await page.click("nav-home");
    await page.until("the question", asked);
    await page.shot("leave.png");
    await page.click("leave-stay");
    await page.until("no question", `!(${asked})`);
    assert.equal(await page.address(), here);

    await page.js("history.back()");
    await page.until("the question", asked);
    await page.until("the address again", `location.pathname + location.search === ${JSON.stringify(here)}`);
    assert.equal(await page.js(`${field("notes-input")}.value`), "draft");
    await page.click("leave-stay");
    await page.until("no question", `!(${asked})`);

    page.leaves = false;
    await page.cdp.send("Page.reload");
    await sleep(500);
    assert.deepEqual(page.dialogs, ["beforeunload"]);
    assert.equal(await page.js(`${field("notes-input")}.value`), "draft", "the page stayed");

    await page.js("history.back()");
    await page.until("the question", asked);
    await page.click("leave-discard");
    await page.until("details", el("details"));
    assert.equal(await page.address(), DOCS);

    // Saved: no question from anyone, and the browser may cache the page again.
    await page.js("history.forward()");
    await page.until("notes", el("notes"));
    await page.reload();
    assert.deepEqual(page.dialogs, ["beforeunload"]);
  },

  async "notes of one document never stand under another"(page) {
    await page.open(`${DOCS}?doc=Document%201&tab=notes`);
    await loaded(page);
    await draft(page);
    await page.click("row-Document 2");
    await page.until("the question", el("leave-question"));
    assert.equal(await page.text("pane-title"), "Document 1");
    await page.click("leave-discard");
    await page.until("document 2", `${el("pane-title")}.textContent === "Document 2"`);
    assert.equal(await page.js(`${field("notes-input")}.value`), "");
  },

  async "a jump to another visit of the same page asks, and goes there"(page) {
    await page.open(`${DOCS}?tab=notes`);
    await page.click("nav-home");
    await page.until("home", el("home"));
    await page.click("nav-p1");
    await loaded(page);
    await page.click("tab-notes");
    await page.until("notes", el("notes"));
    await draft(page);
    await page.js("history.go(-3)");
    await page.until("the question", el("leave-question"));
    await page.until("the address again", "history.state.__nv_entry.split('.')[1] === '3'");
    assert.equal(await page.js(`${field("notes-input")}.value`), "draft");
    await page.click("leave-discard");
    await page.until("the first entry", "history.state.__nv_entry.split('.')[1] === '0'");
    assert.equal(await page.address(), `${DOCS}?tab=notes`);
    assert.equal(await page.js(`${field("notes-input")}.value`), "");
  },

  async "back pressed again and again while the question is open"(page) {
    for (const pause of [0, 5, 30]) {
      await page.open("/app/projects/2");
      await page.click("nav-p1");
      await loaded(page);
      await page.click("tab-notes");
      await page.until("notes", el("notes"));
      await page.click("page-overview");
      await page.until("overview", el("overview"));
      await page.js("history.back()");
      await page.until("notes", el("notes"));
      await draft(page);
      const [here, state, length] = await page.js("[location.href, history.state.__nv_entry, history.length]");
      await page.js(`(async () => { for (let n = 0; n < 3; n++) { history.back(); if (${pause}) await new Promise((r) => setTimeout(r, ${pause})); } })()`);
      await page.until("the question", el("leave-question"));
      await page.until("the entry again", `history.state.__nv_entry === ${JSON.stringify(state)}`);
      await sleep(200);
      assert.deepEqual(await page.js("[location.href, history.state.__nv_entry, history.length]"), [here, state, length]);
      assert.equal(await page.js(`${field("notes-input")}.value`), "draft");
      await page.click("notes-save");
      await page.js("history.forward()");
      await page.until("the entry after it", el("overview"));
    }
  },

  async "a #part the browser follows, a selection, and Back"(page) {
    await page.open(`${DOCS}?doc=Document%201`);
    await loaded(page);
    await page.js("location.hash = 'part'");
    await page.until("the part", "history.state?.__nv_entry");
    await page.click("row-Document 7");
    await page.until("document 7", `${el("pane-title")}.textContent === "Document 7"`);
    await page.js("history.back()");
    await page.until("document 1", `${el("pane-title")}.textContent === "Document 1"`);
    assert.equal(await page.address(), `${DOCS}?doc=Document%201`);
  },

  async "a burst of selections stays with its entry"(page) {
    const burst = `for (let n = 1; n <= 45; n++) document.querySelector('[data-testid="row-Document ' + n + '"]').click()`;
    // Another page right after it: the last selection is still in the entry left behind.
    await page.open("/app/");
    await page.click("nav-p1");
    await loaded(page);
    await page.js(`${burst}; ${el("tab-notes")}.click()`);
    await page.until("notes", el("notes"));
    await page.js("window.__old = true; history.back()");
    await page.until("the last selection", `location.search === "?doc=Document%2045"`);
    // Back right after it: nothing reaches the entry before.
    await sleep(4000);
    await page.js(`${burst}; history.back()`);
    await page.until("home", el("home"));
    await sleep(700);
    assert.equal(await page.address(), "/app/");
  },

  async "a page after a reload has entries of its own"(page) {
    await page.open("/app/");
    await page.click("nav-p1");
    await loaded(page);
    await page.click("page-overview");
    await page.until("overview", el("overview"));
    await page.reload();
    await page.click("nav-p2");
    await page.until("project 2", `${el("project-title")}.textContent === "Project 2"`);
    await page.js("history.go(-2)");
    await page.until("the documents of project 1", `location.pathname === ${JSON.stringify(DOCS)} && ${el("documents")} && ${el("project-title")}.textContent === "Project 1"`);
    // An entry says how many follow it, for the page after a reload.
    const [, position, last] = (await page.js("history.state.__nv_entry")).split(".");
    assert.deepEqual([position, last], ["1", "3"]);
  },
};

const chosen = Object.entries(tests).filter(([name]) => !process.env.ONLY || name.includes(process.env.ONLY));
const { server, origin } = await serve();
let failed = 0;
// Each test has a browser of its own; a few run side by side.
const queue = [...chosen];
await Promise.all(
  Array.from({ length: Math.min(3, queue.length) }, async () => {
    for (let next; (next = queue.shift()); ) {
      const [name, test] = next;
      const chrome = await launchHeadlessChrome(findChromeBinary());
      try {
        const page = new Page(await connectFirstPage(chrome), origin);
        await page.start();
        const start = Date.now();
        await test(page, chrome);
        page.quiet();
        console.log(`  ✓ ${name} (${Date.now() - start} ms)`);
      } catch (err) {
        failed++;
        console.error(`  ✗ ${name}\n${err.stack.split("\n").filter((l) => !/node:internal|Promise.all|:37\d:|:38\d:/.test(l)).slice(0, 25).join("\n")}`);
      } finally {
        await stopChrome(chrome);
      }
    }
  })
);
server.close();
console.log(failed ? `${failed} failed` : `${chosen.length} passed`);
process.exit(failed ? 1 : 0);
