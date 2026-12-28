/**
 * Canonical zero-dependency Headless Chrome discovery, process lifecycle, and raw CDP client
 * shared across all browser E2E suites (`hosts/web-shell`, `examples/fullstack-issues`,
 * `examples/nativeview-docs-site`, `examples/studio-workspace`, and module E2E runners).
 * Uses Node built-ins plus global `WebSocket` and `fetch` (Node 22+).
 */

import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawn, spawnSync } from "node:child_process";

const DEVTOOLS_URL_RE = /DevTools listening on (ws:\/\/[^\s/]+:(\d+)\/devtools\/browser\/[^\s]+)/;

const DARWIN_CHROME_PATHS = [
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "/Applications/Chromium.app/Contents/MacOS/Chromium",
  "/Applications/Google Chrome Canary.app/Contents/MacOS/Google Chrome Canary",
  "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
];

const LINUX_CHROME_PATHS = [
  "/usr/bin/google-chrome",
  "/usr/bin/google-chrome-stable",
  "/usr/bin/chromium",
  "/usr/bin/chromium-browser",
];

const BASE_CHROME_FLAGS = [
  "--no-first-run",
  "--no-default-browser-check",
  "--password-store=basic",
  "--use-mock-keychain",
  "--disable-background-networking",
  "--disable-component-update",
  "--disable-default-apps",
  "--disable-extensions",
  "--disable-sync",
  "--metrics-recording-only",
  "--mute-audio",
];

const activeChromes = new Set();
let exitHookInstalled = false;
let signalHooksInstalled = false;

export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function defaultWhich(cmd, platform) {
  const res = spawnSync(platform === "win32" ? "where" : "which", [cmd], { encoding: "utf8" });
  if (res.status !== 0 || !res.stdout) return null;
  return res.stdout.split(/\r?\n/).map((line) => line.trim()).find(Boolean) || null;
}

function platformChromePaths(platform, env) {
  if (platform === "darwin") return DARWIN_CHROME_PATHS;
  if (platform === "win32") {
    const pf = env.PROGRAMFILES || "C:\\Program Files";
    const pf86 = env["PROGRAMFILES(X86)"] || "C:\\Program Files (x86)";
    return [
      `${pf}\\Google\\Chrome\\Application\\chrome.exe`,
      `${pf86}\\Google\\Chrome\\Application\\chrome.exe`,
      env.LOCALAPPDATA ? `${env.LOCALAPPDATA}\\Google\\Chrome\\Application\\chrome.exe` : null,
    ].filter(Boolean);
  }
  return LINUX_CHROME_PATHS;
}

/**
 * Discovers a local Chrome/Chromium executable across macOS, Linux, Windows, and CI.
 * Precedence: `NV_CHROME_BIN` -> `CHROME_BIN` -> OS install paths -> `PATH` lookup.
 */
export function findChromeBinary(options = {}) {
  const {
    env = process.env,
    platform = process.platform,
    existsSync = fs.existsSync,
    which = defaultWhich,
  } = options;

  const candidates = [env.NV_CHROME_BIN, env.CHROME_BIN, ...platformChromePaths(platform, env)].filter(Boolean);
  for (const candidate of candidates) {
    if (existsSync(candidate)) return candidate;
  }

  const pathCommands =
    platform === "win32"
      ? ["chrome", "chromium"]
      : ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser"];
  for (const cmd of pathCommands) {
    const resolved = which(cmd, platform);
    if (resolved) return resolved;
  }

  throw new Error("Chrome/Chromium binary not found. Set NV_CHROME_BIN or install Google Chrome.");
}

/**
 * Builds deterministic CLI switches for headless Chrome.
 * `extraArgs` are placed right before `initialUrl` (e.g. `["--js-flags=--jitless"]`).
 */
export function buildChromeArgs(options = {}) {
  const {
    userDataDir,
    windowSize = "1280,840",
    remoteDebuggingPort = 0,
    headless = "new",
    sandbox = true,
    disableGpu = false,
    fakeMedia = false,
    extraArgs = [],
    initialUrl = "about:blank",
  } = options;

  const args = [];
  if (headless) args.push(`--headless=${headless}`);
  if (remoteDebuggingPort !== null && remoteDebuggingPort !== undefined) {
    args.push(`--remote-debugging-port=${remoteDebuggingPort}`);
  }
  if (userDataDir) args.push(`--user-data-dir=${userDataDir}`);
  if (!sandbox) args.push("--no-sandbox", "--disable-setuid-sandbox");
  if (disableGpu) args.push("--disable-gpu");
  args.push(...BASE_CHROME_FLAGS);
  if (fakeMedia) args.push("--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream");
  if (windowSize) args.push(`--window-size=${windowSize}`);
  if (extraArgs && extraArgs.length > 0) args.push(...extraArgs);
  if (initialUrl) args.push(initialUrl);
  return args;
}

function cleanupEntrySync(entry) {
  if (!entry.exited && entry.proc && entry.proc.exitCode === null && entry.proc.signalCode === null) {
    try { entry.proc.kill("SIGKILL"); } catch {}
  }
  if (entry.userDataDir) {
    try { fs.rmSync(entry.userDataDir, { recursive: true, force: true }); } catch {}
  }
}

function cleanupAllSync() {
  const snapshot = [...activeChromes];
  activeChromes.clear();
  for (const entry of snapshot) cleanupEntrySync(entry);
  syncCleanupHooks();
}

const onProcessExit = () => cleanupAllSync();
const makeSignalHandler = (signal) => () => {
  cleanupAllSync();
  process.kill(process.pid, signal);
};
const onSigInt = makeSignalHandler("SIGINT");
const onSigTerm = makeSignalHandler("SIGTERM");

function syncCleanupHooks() {
  const hasEntries = activeChromes.size > 0;
  let hasLiveProcs = false;
  for (const entry of activeChromes) {
    if (!entry.exited) {
      hasLiveProcs = true;
      break;
    }
  }
  if (hasEntries && !exitHookInstalled) {
    process.on("exit", onProcessExit);
    exitHookInstalled = true;
  } else if (!hasEntries && exitHookInstalled) {
    process.off("exit", onProcessExit);
    exitHookInstalled = false;
  }
  if (hasLiveProcs && !signalHooksInstalled) {
    process.on("SIGINT", onSigInt);
    process.on("SIGTERM", onSigTerm);
    signalHooksInstalled = true;
  } else if (!hasLiveProcs && signalHooksInstalled) {
    process.off("SIGINT", onSigInt);
    process.off("SIGTERM", onSigTerm);
    signalHooksInstalled = false;
  }
}

function registerChrome(entry) {
  activeChromes.add(entry);
  syncCleanupHooks();
}

function unregisterChrome(entry) {
  if (!entry) return;
  activeChromes.delete(entry);
  syncCleanupHooks();
}

/** Exposes tracked instance count for lifecycle verification in unit tests. */
export function _activeChromeCount() {
  return activeChromes.size;
}

/**
 * Launches headless Chrome with an ephemeral user-data profile and automatic exit/signal cleanup.
 * Accepts either an `extraArgs` array or an options object as the second parameter.
 */
export function launchHeadlessChrome(chromeBin, optionsOrExtraArgs = {}) {
  const bin = chromeBin || findChromeBinary();
  const opts = Array.isArray(optionsOrExtraArgs)
    ? { extraArgs: optionsOrExtraArgs }
    : optionsOrExtraArgs || {};
  const { profilePrefix = "nv-e2e-chrome-", timeoutMs = 15_000, ...argOptions } = opts;

  return new Promise((resolve, reject) => {
    const userDataDir = fs.mkdtempSync(path.join(os.tmpdir(), profilePrefix));
    const args = buildChromeArgs({ ...argOptions, userDataDir });
    let proc;
    try {
      proc = spawn(bin, args, { stdio: ["ignore", "pipe", "pipe"] });
    } catch (err) {
      try { fs.rmSync(userDataDir, { recursive: true, force: true }); } catch {}
      reject(new Error(`Failed to spawn Chrome (${bin}): ${err.message}`));
      return;
    }
    const entry = { proc, userDataDir, exited: false };
    registerChrome(entry);

    let stderrBuf = "";
    let settled = false;
    const fail = (err) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      cleanupEntrySync(entry);
      unregisterChrome(entry);
      reject(err);
    };
    const timer = setTimeout(
      () => fail(new Error(`Timed out waiting for Chrome DevTools endpoint.\nstderr:\n${stderrBuf}`)),
      timeoutMs
    );

    const onStderrData = (chunk) => {
      if (settled) return;
      stderrBuf += chunk.toString("utf8");
      const match = stderrBuf.match(DEVTOOLS_URL_RE);
      if (match) {
        settled = true;
        clearTimeout(timer);
        proc.stderr.off("data", onStderrData);
        // Drain pipes after startup so long E2E sessions cannot block on full OS pipe buffers.
        proc.stderr.resume();
        proc.stdout.resume();
        const chrome = {
          proc,
          userDataDir,
          browserWsUrl: match[1],
          debugPort: Number(match[2]),
          stop: () => stopChrome(chrome),
        };
        resolve(chrome);
      }
    };

    proc.stderr.on("data", onStderrData);
    proc.once("error", (err) => {
      entry.exited = true;
      fail(new Error(`Failed to spawn Chrome (${bin}): ${err.message}`));
    });
    proc.once("exit", (code, signal) => {
      entry.exited = true;
      syncCleanupHooks();
      if (!settled) {
        fail(new Error(`Chrome exited early (code=${code}, signal=${signal}).\nstderr:\n${stderrBuf}`));
      }
    });
  });
}

function waitForProcExit(proc, timeoutMs) {
  if (proc.exitCode !== null || proc.signalCode !== null) return Promise.resolve(true);
  return new Promise((resolve) => {
    const onExit = () => {
      clearTimeout(timer);
      resolve(true);
    };
    const timer = setTimeout(() => {
      proc.off("exit", onExit);
      resolve(false);
    }, timeoutMs);
    timer.unref?.();
    proc.once("exit", onExit);
  });
}

/** Gracefully terminates a Chrome handle (`SIGTERM` -> `SIGKILL`) and removes its temp profile. */
export async function stopChrome(chrome, options = {}) {
  if (!chrome) return;
  const { termTimeoutMs = 3000, killTimeoutMs = 1500 } = options;
  const { proc, userDataDir, browserCdp } = chrome;

  if (browserCdp) {
    try { browserCdp.close(); } catch {}
  }
  if (proc && proc.exitCode === null && proc.signalCode === null) {
    try { proc.kill("SIGTERM"); } catch {}
    const exited = await waitForProcExit(proc, termTimeoutMs);
    if (!exited && proc.exitCode === null && proc.signalCode === null) {
      try { proc.kill("SIGKILL"); } catch {}
      await waitForProcExit(proc, killTimeoutMs);
    }
  }
  if (userDataDir) {
    try { fs.rmSync(userDataDir, { recursive: true, force: true }); } catch {}
  }
  for (const entry of activeChromes) {
    if ((proc && entry.proc === proc) || (userDataDir && entry.userDataDir === userDataDir)) {
      entry.exited = true;
      unregisterChrome(entry);
      break;
    }
  }
}

/** Minimal zero-dependency Chrome DevTools Protocol client over Node's built-in `WebSocket`. */
export class CdpClient {
  constructor(wsUrl, options = {}) {
    this.wsUrl = wsUrl;
    this.defaultTimeoutMs = options.defaultTimeoutMs ?? 30_000;
    this.connectTimeoutMs = options.connectTimeoutMs ?? this.defaultTimeoutMs;
    this._WebSocket = options.WebSocketImpl ?? globalThis.WebSocket;
    this.nextId = 1;
    this.pending = new Map();
    this.listeners = new Map();
    this.ws = null;
  }

  _rejectAll(reason) {
    for (const entry of this.pending.values()) {
      if (entry.timer !== null) clearTimeout(entry.timer);
      entry.reject(new Error(`CDP ${entry.method} aborted: ${reason}`));
    }
    this.pending.clear();
  }

  async connect(timeoutMs = this.connectTimeoutMs) {
    if (typeof this._WebSocket !== "function") {
      throw new Error("Node global WebSocket is required (Node 22+).");
    }
    await new Promise((resolve, reject) => {
      const ws = new this._WebSocket(this.wsUrl);
      this.ws = ws;
      let opened = false;
      let settled = false;
      let timer = null;
      const finish = (err) => {
        if (settled) return;
        settled = true;
        if (timer !== null) { clearTimeout(timer); timer = null; }
        if (err) reject(err);
        else resolve();
      };
      if (timeoutMs > 0 && Number.isFinite(timeoutMs)) {
        timer = setTimeout(() => {
          const msg = `CDP WebSocket handshake timed out after ${timeoutMs}ms`;
          this._rejectAll(msg);
          finish(new Error(msg));
          try { ws.close(); } catch {}
        }, timeoutMs);
      }
      ws.addEventListener("open", () => {
        opened = true;
        finish(null);
      });
      ws.addEventListener("error", (ev) => {
        const msg = `CDP WebSocket error: ${ev?.message || "unknown"}`;
        this._rejectAll(msg);
        finish(new Error(msg));
      });
      ws.addEventListener("close", (ev) => {
        const reason = `CDP WebSocket closed (${ev?.code ?? "unknown"})`;
        this._rejectAll(reason);
        if (!opened) finish(new Error(reason));
      });
      ws.addEventListener("message", (ev) => {
        const msg = JSON.parse(typeof ev.data === "string" ? ev.data : String(ev.data));
        if (msg.id !== undefined) {
          const entry = this.pending.get(msg.id);
          if (entry) {
            this.pending.delete(msg.id);
            if (entry.timer !== null) clearTimeout(entry.timer);
            if (msg.error) entry.reject(new Error(`CDP ${entry.method} failed: ${JSON.stringify(msg.error)}`));
            else entry.resolve(msg.result);
          }
        } else if (msg.method) {
          const handlers = this.listeners.get(msg.method);
          if (handlers && handlers.length > 0) {
            const params = msg.params ?? {};
            for (const fn of [...handlers]) fn(params);
          }
        }
      });
    });
  }

  on(method, handler) {
    let list = this.listeners.get(method);
    if (!list) {
      list = [];
      this.listeners.set(method, list);
    }
    list.push(handler);
    return () => this.off(method, handler);
  }

  off(method, handler) {
    const list = this.listeners.get(method);
    if (!list) return;
    const idx = list.indexOf(handler);
    if (idx >= 0) list.splice(idx, 1);
    if (list.length === 0) this.listeners.delete(method);
  }

  once(method, handler) {
    const wrapper = (params) => {
      this.off(method, wrapper);
      handler(params);
    };
    return this.on(method, wrapper);
  }

  send(method, params = {}, timeoutMs = this.defaultTimeoutMs) {
    return new Promise((resolve, reject) => {
      const openState = this._WebSocket.OPEN ?? 1;
      if (!this.ws || this.ws.readyState !== openState) {
        reject(new Error(`CDP ${method}: WebSocket not open`));
        return;
      }
      const id = this.nextId++;
      let timer = null;
      if (timeoutMs > 0 && Number.isFinite(timeoutMs)) {
        timer = setTimeout(() => {
          this.pending.delete(id);
          reject(new Error(`CDP ${method} timed out after ${timeoutMs}ms`));
        }, timeoutMs);
      }
      this.pending.set(id, { resolve, reject, method, timer });
      try {
        this.ws.send(JSON.stringify({ id, method, params }));
      } catch (err) {
        if (timer !== null) clearTimeout(timer);
        this.pending.delete(id);
        reject(err);
      }
    });
  }

  waitForEvent(method, predicate = () => true, timeoutMs = 15_000, desc = method) {
    return waitForEvent(this, method, predicate, timeoutMs, desc);
  }

  close() {
    this._rejectAll("CDP client closed");
    if (!this.ws) return;
    const openState = this._WebSocket.OPEN ?? 1;
    const connectingState = this._WebSocket.CONNECTING ?? 0;
    if (this.ws.readyState === openState || this.ws.readyState === connectingState) {
      try { this.ws.close(); } catch {}
    }
  }
}

/**
 * Waits for a CDP event matching `predicate`. Returns `{ promise, cancel }` so callers can
 * subscribe before triggering an action and cancel cleanly on errors.
 */
export function waitForEvent(cdp, method, predicate = () => true, timeoutMs = 15_000, desc = method) {
  let timer = null;
  let handler = null;
  const cancel = () => {
    if (timer !== null) { clearTimeout(timer); timer = null; }
    if (handler !== null) { cdp.off(method, handler); handler = null; }
  };
  const promise = new Promise((resolve, reject) => {
    timer = setTimeout(() => {
      cancel();
      reject(new Error(`Timed out waiting for CDP event: ${desc}`));
    }, timeoutMs);
    handler = (params) => {
      let matched = false;
      try {
        matched = Boolean(predicate(params));
      } catch (err) {
        cancel();
        reject(err);
        return;
      }
      if (matched) {
        cancel();
        resolve(params);
      }
    };
    cdp.on(method, handler);
  });
  // Suppress unhandledRejection if a timeout fires before the caller awaits `promise`.
  promise.catch(() => {});
  return { promise, cancel };
}

/** Evaluates `expression` in the page context, awaiting Promises and returning by value. */
export async function evalJs(cdp, expression) {
  const res = await cdp.send("Runtime.evaluate", {
    expression,
    awaitPromise: true,
    returnByValue: true,
  });
  if (res.exceptionDetails) {
    const detail =
      res.exceptionDetails.exception?.description ||
      `${res.exceptionDetails.text} ${JSON.stringify(res.exceptionDetails.exception || {})}`;
    throw new Error(`Page JS evaluation threw: ${detail}`);
  }
  return res.result ? res.result.value : undefined;
}

/** Subscribes to `Page.loadEventFired` before calling `Page.navigate` to avoid load races. */
export async function navigateAndWait(cdp, url, timeoutMs = 15_000) {
  const loaded = waitForEvent(cdp, "Page.loadEventFired", () => true, timeoutMs, `Page.loadEventFired on ${url}`);
  try {
    await cdp.send("Page.navigate", { url });
    await loaded.promise;
  } catch (err) {
    loaded.cancel();
    throw err;
  }
}

export async function setViewport(cdp, width, height, mobile = false, deviceScaleFactor = 1) {
  await cdp.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor, mobile });
}

/** Captures a PNG screenshot, optionally writing it to `filePath`, and returns the PNG `Buffer`. */
export async function capturePng(cdp, filePath, options = {}) {
  const { data } = await cdp.send("Page.captureScreenshot", { format: "png", ...options });
  const buf = Buffer.from(data, "base64");
  if (filePath) fs.writeFileSync(filePath, buf);
  return buf;
}

/** Polls `predicate` until it returns a truthy value or `timeoutMs` elapses. */
export async function pollUntil(desc, predicate, options = {}) {
  const { timeoutMs = 15_000, intervalMs = 40, swallowErrors = false } = options;
  const deadline = Date.now() + timeoutMs;
  let lastErr = null;
  while (Date.now() < deadline) {
    try {
      const value = await predicate();
      if (value) return value;
    } catch (err) {
      if (!swallowErrors) throw err;
      lastErr = err;
    }
    await sleep(intervalMs);
  }
  const suffix = lastErr ? ` (last error: ${lastErr.message || lastErr})` : "";
  throw new Error(`Timed out after ${timeoutMs}ms waiting for ${desc}${suffix}`);
}

/** Records `console.error` calls and uncaught page exceptions (requires `Runtime.enable`). */
export function collectPageErrors(cdp, options = {}) {
  const consoleErrors = options.consoleErrors ?? [];
  const pageErrors = options.pageErrors ?? [];
  const onConsoleError = options.onConsoleError ?? ((text) => consoleErrors.push(text));
  const onPageError = options.onPageError ?? ((text) => pageErrors.push(text));

  const offConsole = cdp.on("Runtime.consoleAPICalled", (params) => {
    if (params.type !== "error") return;
    const text = (params.args || []).map((a) => a.value ?? a.description ?? "").join(" ");
    onConsoleError(text, params);
  });
  const offException = cdp.on("Runtime.exceptionThrown", (params) => {
    const d = params.exceptionDetails;
    onPageError(d?.exception?.description || d?.text || "uncaught exception", params);
  });

  return {
    consoleErrors,
    pageErrors,
    detach() {
      offConsole();
      offException();
    },
  };
}

function resolveDebugPort(chromeOrPort) {
  const port = typeof chromeOrPort === "number" ? chromeOrPort : chromeOrPort?.debugPort;
  if (!port) throw new Error(`Expected Chrome handle or numeric debugPort, got: ${chromeOrPort}`);
  return port;
}

async function fetchCdpJson(url, options) {
  const res = await fetch(url, options);
  if (!res.ok) {
    throw new Error(`CDP HTTP ${res.status} for ${url}`);
  }
  return res.json();
}

export async function listTargets(debugPort) {
  return fetchCdpJson(`http://127.0.0.1:${debugPort}/json/list`);
}

export async function createPageTarget(debugPort, url = "about:blank") {
  return fetchCdpJson(`http://127.0.0.1:${debugPort}/json/new?${encodeURIComponent(url)}`, {
    method: "PUT",
  });
}

export async function waitForTarget(debugPort, targetId, timeoutMs = 8_000, intervalMs = 50) {
  return pollUntil(
    `WS debugger URL for target ${targetId}`,
    async () => (await listTargets(debugPort)).find((t) => t.id === targetId && t.webSocketDebuggerUrl) || null,
    { timeoutMs, intervalMs }
  );
}

/** Connects a `CdpClient` to the browser's first page target. */
export async function connectFirstPage(chromeOrPort, options = {}) {
  const targets = await listTargets(resolveDebugPort(chromeOrPort));
  const pageTarget = targets.find((t) => t.type === "page");
  if (!pageTarget?.webSocketDebuggerUrl) {
    throw new Error(`No inspectable page target found: ${JSON.stringify(targets)}`);
  }
  const cdp = new CdpClient(pageTarget.webSocketDebuggerUrl, options);
  await cdp.connect();
  return cdp;
}

/** Connects a `CdpClient` to the browser-level WebSocket endpoint. */
export async function connectBrowser(chromeOrPort, options = {}) {
  let wsUrl = typeof chromeOrPort === "object" ? chromeOrPort?.browserWsUrl : null;
  if (!wsUrl) {
    const debugPort = resolveDebugPort(chromeOrPort);
    const versionInfo = await fetchCdpJson(`http://127.0.0.1:${debugPort}/json/version`);
    wsUrl = versionInfo.webSocketDebuggerUrl;
  }
  if (!wsUrl) throw new Error("No browser WebSocket debugger URL found");
  const cdp = new CdpClient(wsUrl, options);
  await cdp.connect();
  return cdp;
}
