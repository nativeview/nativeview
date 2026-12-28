import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, it } from "node:test";

import {
  CdpClient,
  _activeChromeCount,
  buildChromeArgs,
  capturePng,
  collectPageErrors,
  connectBrowser,
  connectFirstPage,
  createPageTarget,
  evalJs,
  findChromeBinary,
  launchHeadlessChrome,
  listTargets,
  navigateAndWait,
  pollUntil,
  setViewport,
  stopChrome,
  waitForEvent,
} from "./chrome_cdp.mjs";

class FakeWebSocket {
  static CONNECTING = 0;
  static OPEN = 1;
  static CLOSING = 2;
  static CLOSED = 3;

  constructor(url) {
    this.url = url;
    this.readyState = FakeWebSocket.CONNECTING;
    this.sent = [];
    this._listeners = new Map();
    FakeWebSocket.lastInstance = this;
  }

  addEventListener(type, fn) {
    if (!this._listeners.has(type)) this._listeners.set(type, []);
    this._listeners.get(type).push(fn);
  }

  _emit(type, ev = {}) {
    for (const fn of [...(this._listeners.get(type) || [])]) fn(ev);
  }

  emitOpen() {
    this.readyState = FakeWebSocket.OPEN;
    this._emit("open", {});
  }

  emitMessage(payload) {
    const data = typeof payload === "string" ? payload : JSON.stringify(payload);
    this._emit("message", { data });
  }

  emitError(message) {
    this._emit("error", { message });
  }

  emitClose(code = 1000) {
    this.readyState = FakeWebSocket.CLOSED;
    this._emit("close", { code });
  }

  send(data) {
    this.sent.push(JSON.parse(data));
  }

  close(code = 1000) {
    if (this.readyState === FakeWebSocket.CLOSED) return;
    this.emitClose(code);
  }
}

describe("findChromeBinary", () => {
  it("prefers NV_CHROME_BIN over CHROME_BIN and OS defaults", () => {
    const found = findChromeBinary({
      env: { NV_CHROME_BIN: "/custom/nv-chrome", CHROME_BIN: "/custom/chrome" },
      platform: "darwin",
      existsSync: (p) => p === "/custom/nv-chrome" || p === "/custom/chrome",
      which: () => null,
    });
    assert.equal(found, "/custom/nv-chrome");
  });

  it("falls back to CHROME_BIN when NV_CHROME_BIN is missing on disk", () => {
    const found = findChromeBinary({
      env: { NV_CHROME_BIN: "/missing/chrome", CHROME_BIN: "/custom/chrome" },
      platform: "linux",
      existsSync: (p) => p === "/custom/chrome",
      which: () => null,
    });
    assert.equal(found, "/custom/chrome");
  });

  it("discovers standard macOS, Linux, and Windows Chrome binaries", () => {
    assert.equal(
      findChromeBinary({
        env: {},
        platform: "darwin",
        existsSync: (p) => p === "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        which: () => null,
      }),
      "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser"
    );

    assert.equal(
      findChromeBinary({
        env: {},
        platform: "linux",
        existsSync: (p) => p === "/usr/bin/chromium",
        which: () => null,
      }),
      "/usr/bin/chromium"
    );

    assert.equal(
      findChromeBinary({
        env: { LOCALAPPDATA: "C:\\Users\\ci\\AppData\\Local" },
        platform: "win32",
        existsSync: (p) =>
          p === "C:\\Users\\ci\\AppData\\Local\\Google\\Chrome\\Application\\chrome.exe",
        which: () => null,
      }),
      "C:\\Users\\ci\\AppData\\Local\\Google\\Chrome\\Application\\chrome.exe"
    );
  });

  it("falls back to PATH lookup via which/where and throws a clear error when missing", () => {
    const found = findChromeBinary({
      env: {},
      platform: "linux",
      existsSync: () => false,
      which: (cmd) => (cmd === "chromium-browser" ? "/opt/bin/chromium-browser" : null),
    });
    assert.equal(found, "/opt/bin/chromium-browser");

    assert.throws(
      () =>
        findChromeBinary({
          env: {},
          platform: "linux",
          existsSync: () => false,
          which: () => null,
        }),
      /NV_CHROME_BIN/
    );
  });
});

describe("buildChromeArgs", () => {
  it("constructs default headless switches with extraArgs before about:blank", () => {
    const args = buildChromeArgs({
      userDataDir: "/tmp/profile-1",
      extraArgs: ["--js-flags=--jitless", "--force-device-scale-factor=2"],
    });
    assert.ok(args.includes("--headless=new"));
    assert.ok(args.includes("--remote-debugging-port=0"));
    assert.ok(args.includes("--user-data-dir=/tmp/profile-1"));
    assert.ok(args.includes("--password-store=basic"));
    assert.ok(args.includes("--use-mock-keychain"));
    assert.ok(args.includes("--window-size=1280,840"));
    assert.ok(!args.includes("--no-sandbox"));
    assert.ok(!args.includes("--disable-gpu"));
    assert.ok(!args.includes("--use-fake-device-for-media-stream"));

    const jitlessIdx = args.indexOf("--js-flags=--jitless");
    const scaleIdx = args.indexOf("--force-device-scale-factor=2");
    const urlIdx = args.indexOf("about:blank");
    assert.equal(urlIdx, args.length - 1);
    assert.ok(jitlessIdx > 0 && jitlessIdx < scaleIdx && scaleIdx < urlIdx);
  });

  it("supports sandbox=false, disableGpu=true, fakeMedia=true, and custom windowSize", () => {
    const args = buildChromeArgs({
      userDataDir: "/tmp/profile-2",
      windowSize: "1440,900",
      sandbox: false,
      disableGpu: true,
      fakeMedia: true,
      initialUrl: null,
    });
    assert.ok(args.includes("--no-sandbox"));
    assert.ok(args.includes("--disable-setuid-sandbox"));
    assert.ok(args.includes("--disable-gpu"));
    assert.ok(args.includes("--use-fake-ui-for-media-stream"));
    assert.ok(args.includes("--use-fake-device-for-media-stream"));
    assert.ok(args.includes("--window-size=1440,900"));
    assert.ok(!args.includes("about:blank"));
  });
});

describe("CdpClient protocol routing", () => {
  async function connectFake(options = {}) {
    const client = new CdpClient("ws://127.0.0.1:9222/devtools/page/1", {
      WebSocketImpl: FakeWebSocket,
      ...options,
    });
    const connectPromise = client.connect();
    const ws = FakeWebSocket.lastInstance;
    ws.emitOpen();
    await connectPromise;
    return { client, ws };
  }

  it("correlates out-of-order responses and rejects CDP errors with method name", async () => {
    const { client, ws } = await connectFake();
    const p1 = client.send("Page.enable");
    const p2 = client.send("Runtime.evaluate", { expression: "1 + 1" });
    const p3 = client.send("Bad.method");

    assert.equal(ws.sent.length, 3);
    ws.emitMessage({ id: ws.sent[1].id, result: { result: { value: 2 } } });
    ws.emitMessage({ id: ws.sent[0].id, result: {} });
    ws.emitMessage({ id: ws.sent[2].id, error: { code: -32601, message: "not found" } });

    assert.deepEqual(await p2, { result: { value: 2 } });
    assert.deepEqual(await p1, {});
    await assert.rejects(p3, /CDP Bad\.method failed/);
    client.close();
  });

  it("routes events with on/off/once safely even when listeners unsubscribe during dispatch", async () => {
    const { client, ws } = await connectFake();
    const seen = [];
    const offA = client.on("Test.event", (p) => {
      seen.push(`a:${p.n}`);
      if (p.n === 1) offA();
    });
    client.once("Test.event", (p) => seen.push(`once:${p.n}`));
    client.on("Test.event", (p) => seen.push(`b:${p.n}`));

    ws.emitMessage({ method: "Test.event", params: { n: 1 } });
    ws.emitMessage({ method: "Test.event", params: { n: 2 } });

    assert.deepEqual(seen, ["a:1", "once:1", "b:1", "b:2"]);
    client.close();
  });

  it("supports waitForEvent matching, cancel, timeout, and navigateAndWait ordering", async () => {
    const { client, ws } = await connectFake();
    const waiting = waitForEvent(client, "Network.responseReceived", (p) => p.status === 200, 500);
    ws.emitMessage({ method: "Network.responseReceived", params: { status: 302 } });
    ws.emitMessage({ method: "Network.responseReceived", params: { status: 200, ok: true } });
    assert.deepEqual(await waiting.promise, { status: 200, ok: true });

    const cancelled = waitForEvent(client, "Page.loadEventFired", () => true, 50);
    cancelled.cancel();

    const timedOut = waitForEvent(client, "Never.happens", () => true, 25, "never");
    await assert.rejects(timedOut.promise, /Timed out waiting for CDP event: never/);

    const navPromise = navigateAndWait(client, "https://example.test", 500);
    assert.equal(ws.sent[0].method, "Page.navigate");
    ws.emitMessage({ id: ws.sent[0].id, result: { frameId: "f1" } });
    ws.emitMessage({ method: "Page.loadEventFired", params: { timestamp: 1 } });
    await navPromise;
    client.close();
  });

  it("rejects in-flight requests on timeout, close, and errors, and collects page errors", async () => {
    const { client, ws } = await connectFake({ defaultTimeoutMs: 40 });
    await assert.rejects(client.send("Slow.cmd"), /timed out after 40ms/);
    assert.equal(client.pending.size, 0);

    const errors = collectPageErrors(client);
    ws.emitMessage({
      method: "Runtime.consoleAPICalled",
      params: { type: "log", args: [{ value: "ignored" }] },
    });
    ws.emitMessage({
      method: "Runtime.consoleAPICalled",
      params: { type: "error", args: [{ value: "boom" }, { description: "42" }] },
    });
    ws.emitMessage({
      method: "Runtime.exceptionThrown",
      params: { exceptionDetails: { text: "Uncaught", exception: { description: "Error: bad" } } },
    });
    assert.deepEqual(errors.consoleErrors, ["boom 42"]);
    assert.deepEqual(errors.pageErrors, ["Error: bad"]);
    errors.detach();

    const inflight = client.send("Pending.cmd", {}, 5000);
    client.close();
    await assert.rejects(inflight, /aborted/);
    await assert.rejects(client.send("After.close"), /WebSocket not open/);
  });

  it("rejects connect() on WebSocket handshake timeout and checks HTTP status in target helpers", async () => {
    const client = new CdpClient("ws://127.0.0.1:9222/devtools/page/hung", {
      WebSocketImpl: FakeWebSocket,
      connectTimeoutMs: 30,
    });
    await assert.rejects(client.connect(), /handshake timed out after 30ms/);

    const origFetch = globalThis.fetch;
    globalThis.fetch = async () => ({
      ok: false,
      status: 502,
      json: async () => {
        throw new Error("must not call json() on non-OK HTTP response");
      },
    });
    try {
      await assert.rejects(listTargets(9222), /CDP HTTP 502/);
      await assert.rejects(createPageTarget(9222), /CDP HTTP 502/);
      await assert.rejects(connectBrowser(9222), /CDP HTTP 502/);
    } finally {
      globalThis.fetch = origFetch;
    }
  });

  it("polls conditions cleanly with pollUntil", async () => {
    let attempts = 0;
    const val = await pollUntil(
      "counter",
      () => {
        attempts++;
        if (attempts < 3) throw new Error("not ready");
        return "ready";
      },
      { timeoutMs: 500, intervalMs: 5, swallowErrors: true }
    );
    assert.equal(val, "ready");
    assert.equal(attempts, 3);
  });
});

describe("harness wrapper exports parity", () => {
  it("preserves all expected exports on the four refactored harnesses", async () => {
    const [webShell, fullstack, docsSite, studio] = await Promise.all([
      import("../../hosts/web-shell/e2e/cdp.mjs"),
      import("../../examples/fullstack-issues/e2e/harness.mjs"),
      import("../../examples/nativeview-docs-site/e2e/suites/harness.mjs"),
      import("../../examples/studio-workspace/e2e/sync/cdp.mjs"),
    ]);

    for (const name of [
      "MIME_TYPES",
      "findChromeBinary",
      "startStaticServer",
      "launchHeadlessChrome",
      "CdpClient",
      "evalJs",
      "connectFirstPage",
      "stopChrome",
    ]) {
      assert.ok(name in webShell, `hosts/web-shell/e2e/cdp.mjs missing export: ${name}`);
    }

    for (const name of [
      "REPO_ROOT",
      "WEB_SHELL_DIR",
      "ISSUES_PKG_DIR",
      "COMMENTS_RPC",
      "STATS_RPC",
      "visibleJs",
      "assert",
      "parseArgs",
      "findChromeBinary",
      "runChecked",
      "startProbeServer",
      "startIssuesServer",
      "launchHeadlessChrome",
      "CdpClient",
      "evalJs",
      "waitFor",
      "openTab",
      "watchCspViolations",
      "waitUntil",
      "deepCountJs",
      "waitForEvent",
      "navigateAndWait",
      "navigateDocument",
      "sleep",
      "setInputValue",
      "capturePng",
    ]) {
      assert.ok(name in fullstack, `examples/fullstack-issues/e2e/harness.mjs missing export: ${name}`);
    }

    for (const name of [
      "parseArgs",
      "findChromeBinary",
      "startStaticServer",
      "launchHeadlessChrome",
      "stopChrome",
      "CdpSession",
      "assert",
      "createPageCdp",
      "COLLAPSED_JS",
    ]) {
      assert.ok(
        name in docsSite,
        `examples/nativeview-docs-site/e2e/suites/harness.mjs missing export: ${name}`
      );
    }

    for (const name of [
      "REPO_ROOT",
      "WEB_SHELL_DIR",
      "STUDIO_PKG_MANIFEST",
      "SERVER_BIN",
      "assert",
      "sleep",
      "parseArgs",
      "findChromeBinary",
      "ensureBuilt",
      "CdpClient",
      "computeSpkiPinFromCertHex",
      "launchChrome",
      "openTab",
      "evalJs",
      "waitFor",
      "clickTestId",
      "typeIntoTestId",
      "saveScreenshot",
    ]) {
      assert.ok(name in studio, `examples/studio-workspace/e2e/sync/cdp.mjs missing export: ${name}`);
    }
  });
});

describe("headless Chrome live lifecycle", () => {
  it("cleans up temp profile and tracking when spawning a missing or invalid binary fails", async () => {
    const before = _activeChromeCount();
    await assert.rejects(
      launchHeadlessChrome("/nonexistent/nv-missing-chrome-bin", { timeoutMs: 2000 }),
      /Failed to spawn Chrome/
    );
    assert.equal(_activeChromeCount(), before);

    // Synchronous spawn throw (NUL byte in path) must also delete the ephemeral profile directory.
    const prefix = `nv-cdp-sync-throw-${process.pid}-`;
    await assert.rejects(
      launchHeadlessChrome("/bad\0bin", { profilePrefix: prefix, timeoutMs: 2000 }),
      /Failed to spawn Chrome/
    );
    assert.equal(_activeChromeCount(), before);
    const leaked = fs.readdirSync(os.tmpdir()).filter((n) => n.startsWith(prefix));
    assert.deepEqual(leaked, [], "synchronous spawn failure must not leak temp userDataDir");
  });

  it("launches headless Chrome with custom flags, evaluates JS, captures PNG, and shuts down cleanly", async (t) => {
    let chromeBin;
    try {
      chromeBin = findChromeBinary();
    } catch {
      t.skip("Chrome/Chromium binary not installed in this environment");
      return;
    }

    const tmpShot = path.join(os.tmpdir(), `nv-cdp-smoke-${process.pid}-${Date.now()}.png`);
    const chrome = await launchHeadlessChrome(chromeBin, {
      profilePrefix: "nv-cdp-unit-smoke-",
      extraArgs: ["--js-flags=--jitless"],
    });
    const pid = chrome.proc.pid;

    try {
      assert.ok(chrome.debugPort > 0, "debugPort should be assigned");
      assert.match(chrome.browserWsUrl, /^ws:\/\/.+\/devtools\/browser\//);
      assert.ok(fs.existsSync(chrome.userDataDir), "temp profile should exist while running");
      assert.equal(_activeChromeCount(), 1);

      const cdp = await connectFirstPage(chrome);
      try {
        await cdp.send("Page.enable");
        await cdp.send("Runtime.enable");
        await setViewport(cdp, 640, 480);

        const errors = collectPageErrors(cdp);
        const html = "<!doctype html><html><body><h1 id='t'>Chrome CDP OK</h1></body></html>";
        await navigateAndWait(cdp, `data:text/html;charset=utf-8,${encodeURIComponent(html)}`);

        const title = await evalJs(cdp, `document.getElementById("t").textContent`);
        assert.equal(title, "Chrome CDP OK");

        await evalJs(cdp, `console.error("smoke-console-err")`);
        await pollUntil("console error captured", () => errors.consoleErrors.length > 0, {
          timeoutMs: 2000,
        });
        assert.deepEqual(errors.consoleErrors, ["smoke-console-err"]);

        const png = await capturePng(cdp, tmpShot);
        assert.ok(png.length > 100);
        assert.deepEqual(png.subarray(0, 8), Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]));
        assert.ok(fs.existsSync(tmpShot));
      } finally {
        cdp.close();
      }
    } finally {
      await stopChrome(chrome);
      fs.rmSync(tmpShot, { force: true });
    }

    // Idempotent second stop should succeed cleanly.
    await stopChrome(chrome);
    assert.equal(_activeChromeCount(), 0);
    assert.equal(fs.existsSync(chrome.userDataDir), false, "temp profile must be deleted");
    assert.ok(
      chrome.proc.exitCode !== null || chrome.proc.signalCode !== null,
      "Chrome process must have exited"
    );
    assert.throws(() => process.kill(pid, 0), { code: "ESRCH" }, "no stray Chrome process left");
  });
});
