import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawn, spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
export const REPO_ROOT = path.resolve(__dirname, "../../../..");
export const WEB_SHELL_DIR = path.join(REPO_ROOT, "hosts/web-shell");
export const STUDIO_PKG_MANIFEST = path.join(WEB_SHELL_DIR, "pkg/studio/manifest.json");
export const SERVER_BIN = path.join(
  process.env.CARGO_TARGET_DIR || path.join(REPO_ROOT, "target"),
  "debug",
  process.platform === "win32" ? "studio-sync-server.exe" : "studio-sync-server",
);

export function assert(cond, msg) {
  if (!cond) throw new Error(`Assertion failed: ${msg}`);
}

export function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

export function parseArgs(argv) {
  let rebuild = false;
  let screenshotDir = null;
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === "--rebuild") rebuild = true;
    else if (argv[i] === "--screenshot-dir" && argv[i + 1]) {
      screenshotDir = path.resolve(argv[++i]);
    }
  }
  return { rebuild, screenshotDir };
}

export function findChromeBinary() {
  const candidates = [
    process.env.NV_CHROME_BIN,
    process.env.CHROME_BIN,
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Google Chrome Canary.app/Contents/MacOS/Google Chrome Canary",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
    "/usr/bin/google-chrome",
    "/usr/bin/google-chrome-stable",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
  ].filter(Boolean);
  for (const bin of candidates) {
    if (fs.existsSync(bin)) return bin;
  }
  for (const name of ["google-chrome", "chromium", "chromium-browser"]) {
    const res = spawnSync("which", [name], { encoding: "utf8" });
    if (res.status === 0 && res.stdout.trim()) return res.stdout.trim();
  }
  throw new Error("Headless Chrome/Chromium binary not found (set NV_CHROME_BIN).");
}

export function ensureBuilt(rebuild) {
  if (rebuild || !fs.existsSync(SERVER_BIN)) {
    console.log("==> Building studio-sync-server (-p nativeview-studio-sync-server)...");
    const res = spawnSync(
      "cargo",
      [
        "build",
        "--locked",
        "-p",
        "nativeview-studio-sync-server",
        "--bin",
        "studio-sync-server",
      ],
      { cwd: REPO_ROOT, stdio: "inherit" },
    );
    if (res.status !== 0) throw new Error(`studio-sync-server build failed (exit ${res.status})`);
  }
  if (rebuild || !fs.existsSync(STUDIO_PKG_MANIFEST)) {
    console.log("==> Building hosts/web-shell Studio WASM bundle (--dev studio)...");
    const res = spawnSync("bash", [path.join(WEB_SHELL_DIR, "build.sh"), "--dev", "studio"], {
      cwd: REPO_ROOT,
      stdio: "inherit",
    });
    if (res.status !== 0) throw new Error(`web-shell studio WASM build failed (exit ${res.status})`);
  }
}

export class CdpClient {
  constructor(wsUrl) {
    this.wsUrl = wsUrl;
    this.nextId = 1;
    this.pending = new Map();
    this.listeners = new Map();
    this.ws = null;
  }

  async connect() {
    this.ws = new WebSocket(this.wsUrl);
    await new Promise((resolve, reject) => {
      this.ws.addEventListener("open", () => resolve(), { once: true });
      this.ws.addEventListener("error", (e) => reject(new Error(`CDP WS error: ${e.message || e}`)), {
        once: true,
      });
    });
    this.ws.addEventListener("message", (ev) => {
      const msg = JSON.parse(String(ev.data));
      if (msg.id) {
        const entry = this.pending.get(msg.id);
        if (entry) {
          clearTimeout(entry.timer);
          this.pending.delete(msg.id);
          if (msg.error) entry.reject(new Error(`CDP ${entry.method}: ${JSON.stringify(msg.error)}`));
          else entry.resolve(msg.result);
        }
      } else if (msg.method) {
        const cbs = this.listeners.get(msg.method);
        if (cbs) {
          for (const cb of cbs) cb(msg.params || {});
        }
      }
    });
  }

  on(method, cb) {
    if (!this.listeners.has(method)) this.listeners.set(method, []);
    this.listeners.get(method).push(cb);
  }

  send(method, params = {}, timeoutMs = 15_000) {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`CDP timeout (${timeoutMs} ms) waiting for ${method}`));
      }, timeoutMs);
      this.pending.set(id, { resolve, reject, method, timer });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }

  close() {
    for (const entry of this.pending.values()) {
      clearTimeout(entry.timer);
      entry.reject(new Error(`CDP closed while waiting for ${entry.method}`));
    }
    this.pending.clear();
    try {
      this.ws?.close();
    } catch {}
  }
}

export function computeSpkiPinFromCertHex(derHex) {
  if (!derHex) return null;
  const x509 = new crypto.X509Certificate(Buffer.from(derHex, "hex"));
  const spkiDer = x509.publicKey.export({ type: "spki", format: "der" });
  return crypto.createHash("sha256").update(spkiDer).digest("base64");
}

export async function launchChrome(chromeBin, spkiPins = []) {
  const userDataDir = fs.mkdtempSync(path.join(os.tmpdir(), "nv-studio-sync-cdp-"));
  const chromeArgs = [
    "--headless=new",
    "--remote-debugging-port=0",
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-gpu",
    "--disable-background-timer-throttling",
    "--disable-renderer-backgrounding",
    "--disable-backgrounding-occluded-windows",
    "--window-size=1280,860",
    `--user-data-dir=${userDataDir}`,
  ];
  const validPins = spkiPins.filter(Boolean);
  if (validPins.length > 0) {
    chromeArgs.push(`--ignore-certificate-errors-spki-list=${validPins.join(",")}`);
  } else {
    chromeArgs.push("--ignore-certificate-errors", "--allow-insecure-localhost");
  }
  if (process.env.NV_CHROME_NETLOG) {
    chromeArgs.push(`--log-net-log=${process.env.NV_CHROME_NETLOG}`);
  }
  chromeArgs.push("about:blank");
  const proc = spawn(chromeBin, chromeArgs, { stdio: ["ignore", "pipe", "pipe"] });

  let stderrBuf = "";
  const debugPort = await new Promise((resolve, reject) => {
    const timer = setTimeout(
      () => reject(new Error(`Chrome startup timed out. stderr:\n${stderrBuf}`)),
      15_000,
    );
    const onData = (chunk) => {
      stderrBuf += chunk.toString("utf8");
      const m = stderrBuf.match(/DevTools listening on ws:\/\/[^:]+:(\d+)\//);
      if (m) {
        clearTimeout(timer);
        resolve(Number(m[1]));
      }
    };
    proc.stderr.on("data", onData);
    proc.on("exit", (code) => {
      clearTimeout(timer);
      reject(new Error(`Chrome exited early (${code}). stderr:\n${stderrBuf}`));
    });
  });

  const versionRes = await fetch(`http://127.0.0.1:${debugPort}/json/version`);
  const versionInfo = await versionRes.json();
  const browserCdp = new CdpClient(versionInfo.webSocketDebuggerUrl);
  await browserCdp.connect();

  return {
    proc,
    debugPort,
    userDataDir,
    browserCdp,
    async stop() {
      browserCdp.close();
      try {
        proc.kill("SIGTERM");
      } catch {}
      await sleep(150);
      try {
        proc.kill("SIGKILL");
      } catch {}
      fs.rmSync(userDataDir, { recursive: true, force: true });
    },
  };
}

export async function openTab(debugPort, browserCdp, label) {
  const { browserContextId } = await browserCdp.send("Target.createBrowserContext");
  const { targetId } = await browserCdp.send("Target.createTarget", {
    url: "about:blank",
    newWindow: true,
    browserContextId,
  });
  const deadline = Date.now() + 8_000;
  let wsUrl = null;
  while (Date.now() < deadline && !wsUrl) {
    const listRes = await fetch(`http://127.0.0.1:${debugPort}/json/list`);
    const targets = await listRes.json();
    const match = targets.find((t) => t.id === targetId && t.webSocketDebuggerUrl);
    if (match) wsUrl = match.webSocketDebuggerUrl;
    else await sleep(50);
  }
  assert(wsUrl, `Failed to discover WS debugger URL for tab ${label}`);
  const cdp = new CdpClient(wsUrl);
  await cdp.connect();
  const errors = [];
  await cdp.send("Page.enable");
  await cdp.send("DOM.enable");
  await cdp.send("Network.enable");
  await cdp.send("Runtime.enable");
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 1280,
    height: 860,
    deviceScaleFactor: 1,
    mobile: false,
  });
  cdp.on("Runtime.exceptionThrown", (p) => {
    errors.push(`exception(${label}): ${JSON.stringify(p.exceptionDetails?.text || p)}`);
  });
  const reqUrls = new Map();
  const reqStatus = new Map();
  cdp.on("Network.requestWillBeSent", (p) => {
    if (p.requestId && p.request?.url) reqUrls.set(p.requestId, p.request.url);
  });
  cdp.on("Network.responseReceived", (p) => {
    if (p.requestId && p.response) {
      reqStatus.set(p.requestId, `${p.response.status}/${p.response.protocol}`);
    }
  });
  cdp.on("Runtime.consoleAPICalled", (p) => {
    if (p.type === "error") {
      const txt = (p.args || []).map((a) => a.value ?? a.description ?? "").join(" ");
      errors.push(`console.error(${label}): ${txt}`);
    }
  });
  cdp.on("Network.loadingFailed", (p) => {
    if (!p.canceled) {
      const u = reqUrls.get(p.requestId) || p.requestId;
      const st = reqStatus.get(p.requestId) || "no-resp";
      errors.push(
        `net.fail(${label}): ${p.errorText || "unknown"} blocked=${p.blockedReason || "none"} st=${st} (${p.type || ""}) url=${u}`,
      );
    }
  });
  return { targetId, cdp, errors };
}

export async function evalJs(cdp, expr) {
  const res = await cdp.send("Runtime.evaluate", {
    expression: expr,
    returnByValue: true,
    awaitPromise: true,
  });
  if (res.exceptionDetails) {
    throw new Error(`JS error: ${JSON.stringify(res.exceptionDetails)}`);
  }
  return res.result?.value;
}

export async function waitFor(label, fn, timeoutMs = 12_000, intervalMs = 60) {
  const deadline = Date.now() + timeoutMs;
  let lastErr = null;
  while (Date.now() < deadline) {
    try {
      const val = await fn();
      if (val) return val;
    } catch (e) {
      lastErr = e;
    }
    await sleep(intervalMs);
  }
  throw new Error(`Timed out waiting for: ${label}${lastErr ? ` (last error: ${lastErr.message})` : ""}`);
}

export async function clickTestId(cdp, testId) {
  const box = await waitFor(`visible [data-testid="${testId}"]`, async () => {
    return evalJs(
      cdp,
      `(() => {
        const el = document.querySelector('[data-testid=${JSON.stringify(testId)}]');
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return r.width > 0 && r.height > 0 ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null;
      })()`,
    );
  });
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseMoved",
    x: box.x,
    y: box.y,
    buttons: 0,
  });
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mousePressed",
    x: box.x,
    y: box.y,
    button: "left",
    clickCount: 1,
    buttons: 1,
  });
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: box.x,
    y: box.y,
    button: "left",
    clickCount: 1,
    buttons: 0,
  });
}

export async function typeIntoTestId(cdp, testId, text) {
  await clickTestId(cdp, testId);
  await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid=${JSON.stringify(testId)}]');
      if (!el) return false;
      el.focus();
      el.value = "";
      el.dispatchEvent(new Event("input", { bubbles: true }));
      return true;
    })()`,
  );
  await cdp.send("Input.insertText", { text });
  await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid=${JSON.stringify(testId)}]');
      if (el) el.dispatchEvent(new Event("input", { bubbles: true }));
    })()`,
  );
}

export async function saveScreenshot(cdp, dir, name) {
  if (!dir) return;
  fs.mkdirSync(dir, { recursive: true });
  const t0 = Date.now();
  const { data } = await cdp.send("Page.captureScreenshot", {
    format: "png",
    fromSurface: true,
    optimizeForSpeed: true,
  });
  const outPath = path.join(dir, name);
  fs.writeFileSync(outPath, Buffer.from(data, "base64"));
  console.log(`    [screenshot] ${outPath} (${Date.now() - t0} ms)`);
}
