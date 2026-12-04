#!/usr/bin/env node
/**
 * Real Live 3-Tier Chrome CDP + Native QUIC E2E Suite for Aether Studio (`nativeview-sync` Slice 4).
 *
 * Drives ALL THREE TIERS simultaneously in ONE live `studio-sync-server` Room:
 * - Tier 1 (Tab 1 & Tab 2): Real Headless Chrome WASM Studio (`nativeview-sync-web`) over TLS WSS.
 * - Tier 2 (Native Rust): Real `WireSyncTransport` peer over QUIC (`studio-sync-server --native-peer`).
 * - Tier 3 (Tab 3): Real Headless Chrome tab with JavaScript DISABLED via CDP
 *   (`Emulation.setScriptExecutionDisabled({ value: true })`) streaming HTTP/2 Declarative Shadow DOM
 *   `<slot>` updates and submitting 0-JS `<form method="POST" target="nv-sink">` (`204 No Content`).
 *
 * Usage:
 *   node examples/studio-workspace/e2e/sync_three_tier_e2e.mjs [--rebuild] [--screenshot-dir <dir>]
 */

import crypto from "node:crypto";
import fs from "node:fs";
import https from "node:https";
import os from "node:os";
import path from "node:path";
import { spawn, spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, "../../..");
const WEB_SHELL_DIR = path.join(REPO_ROOT, "hosts/web-shell");
const STUDIO_PKG_MANIFEST = path.join(WEB_SHELL_DIR, "pkg/studio/manifest.json");
const SERVER_BIN = path.join(
  process.env.CARGO_TARGET_DIR || path.join(REPO_ROOT, "target"),
  "debug",
  process.platform === "win32" ? "studio-sync-server.exe" : "studio-sync-server",
);

function assert(cond, msg) {
  if (!cond) throw new Error(`Assertion failed: ${msg}`);
}

function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

function parseArgs(argv) {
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

function findChromeBinary() {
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

function ensureBuilt(rebuild) {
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

class CdpClient {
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

function computeSpkiPinFromCertHex(derHex) {
  if (!derHex) return null;
  const x509 = new crypto.X509Certificate(Buffer.from(derHex, "hex"));
  const spkiDer = x509.publicKey.export({ type: "spki", format: "der" });
  return crypto.createHash("sha256").update(spkiDer).digest("base64");
}

async function launchChrome(chromeBin, spkiPins = []) {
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

async function openTab(debugPort, browserCdp, label) {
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

async function evalJs(cdp, expr) {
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

async function waitFor(label, fn, timeoutMs = 12_000, intervalMs = 60) {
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

async function clickTestId(cdp, testId) {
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

async function typeIntoTestId(cdp, testId, text) {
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

// ============================================================================
// Pure CDP DOM tree helpers (ZERO page JS execution — works with JS DISABLED!)
// ============================================================================

function walkDomNodes(node, visit) {
  if (!node) return;
  visit(node);
  if (Array.isArray(node.shadowRoots)) {
    for (const sr of node.shadowRoots) walkDomNodes(sr, visit);
  }
  if (Array.isArray(node.children)) {
    for (const ch of node.children) walkDomNodes(ch, visit);
  }
}

function getAttr(node, name) {
  const attrs = node.attributes || [];
  for (let i = 0; i < attrs.length; i += 2) {
    if (attrs[i] === name) return attrs[i + 1];
  }
  return null;
}

function extractText(node) {
  let out = "";
  walkDomNodes(node, (n) => {
    if (n.nodeType === 3 && n.nodeValue) out += n.nodeValue;
  });
  return out;
}

async function inspectZeroJsDom(cdp) {
  const { root } = await cdp.send("DOM.getDocument", { depth: -1, pierce: true });
  const outputSlots = [];
  let hasShadowRoot = false;
  let hasScriptTag = false;
  let hasSinkIframe = false;
  let titleInputNodeId = null;
  let titleSubmitNodeId = null;

  walkDomNodes(root, (n) => {
    if (n.shadowRootType === "open") hasShadowRoot = true;
    if (n.nodeName === "SCRIPT") hasScriptTag = true;
    if (n.nodeName === "IFRAME" && getAttr(n, "name") === "nv-sink") hasSinkIframe = true;
    if (getAttr(n, "data-nv-slot") === "studio-live-output") {
      outputSlots.push(n);
    }
    const tid = getAttr(n, "data-testid");
    if (tid === "dsd-title-input" && n.nodeName === "INPUT") {
      titleInputNodeId = n.nodeId;
    } else if (tid === "dsd-title-input" && !titleInputNodeId) {
      // If data-testid sits on a wrapper around <input>, walk inside it.
      walkDomNodes(n, (sub) => {
        if (sub.nodeName === "INPUT" && !titleInputNodeId) titleInputNodeId = sub.nodeId;
      });
    }
    if (tid === "dsd-title-submit") {
      titleSubmitNodeId = n.nodeId;
    }
  });

  const latestSlot = outputSlots.length > 0 ? outputSlots[outputSlots.length - 1] : null;
  const fullText = latestSlot ? extractText(latestSlot) : extractText(root);
  let latestBox = null;
  let supersededVisibleCount = 0;
  const findRenderedBoxNode = (slotNode) => {
    let target = null;
    walkDomNodes(slotNode, (sub) => {
      if (!target && getAttr(sub, "data-testid") === "dsd-live-output") {
        target = sub;
      }
    });
    return target || (slotNode.children && slotNode.children[0]) || slotNode;
  };
  if (latestSlot) {
    const boxTarget = findRenderedBoxNode(latestSlot);
    try {
      const { model } = await cdp.send("DOM.getBoxModel", { nodeId: boxTarget.nodeId });
      latestBox = { width: model.width, height: model.height };
    } catch {}
    for (let i = 0; i < outputSlots.length - 1; i++) {
      const prevTarget = findRenderedBoxNode(outputSlots[i]);
      try {
        const { model } = await cdp.send("DOM.getBoxModel", { nodeId: prevTarget.nodeId });
        if (model && model.width > 0 && model.height > 0) supersededVisibleCount += 1;
      } catch {}
    }
  }
  return {
    hasShadowRoot,
    hasScriptTag,
    hasSinkIframe,
    outputSlotCount: outputSlots.length,
    supersededVisibleCount,
    latestText: fullText,
    latestBox,
    titleInputNodeId,
    titleSubmitNodeId,
  };
}

async function clickNodeIdViaCdp(cdp, nodeId) {
  const { model } = await cdp.send("DOM.getBoxModel", { nodeId });
  const q = model.border; // [x1,y1, x2,y2, x3,y3, x4,y4]
  const x = (q[0] + q[2] + q[4] + q[6]) / 4;
  const y = (q[1] + q[3] + q[5] + q[7]) / 4;
  assert(model.width > 0 && model.height > 0, `nodeId ${nodeId} has zero box`);
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, buttons: 0 });
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mousePressed",
    x,
    y,
    button: "left",
    clickCount: 1,
    buttons: 1,
  });
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x,
    y,
    button: "left",
    clickCount: 1,
    buttons: 0,
  });
}

// ============================================================================
// Server & Native Rust Peer process drivers
// ============================================================================

async function startStudioSyncServer() {
  const proc = spawn(SERVER_BIN, ["--web-dir", WEB_SHELL_DIR], {
    cwd: REPO_ROOT,
    stdio: ["ignore", "pipe", "pipe"],
  });
  let stderr = "";
  proc.stderr.on("data", (d) => {
    stderr += d.toString("utf8");
  });
  const info = {};
  let buf = "";
  await new Promise((resolve, reject) => {
    const timer = setTimeout(
      () => reject(new Error(`studio-sync-server startup timed out. stderr:\n${stderr}`)),
      15_000,
    );
    proc.stdout.on("data", (chunk) => {
      buf += chunk.toString("utf8");
      const lines = buf.split("\n");
      buf = lines.pop() || "";
      for (const line of lines) {
        const trimmed = line.trim();
        const eq = trimmed.indexOf("=");
        if (eq > 0) {
          info[trimmed.slice(0, eq)] = trimmed.slice(eq + 1);
        }
        if (trimmed === "READY=1") {
          clearTimeout(timer);
          resolve();
        }
      }
    });
    proc.on("exit", (code) => {
      clearTimeout(timer);
      reject(new Error(`studio-sync-server exited early (${code}). stderr:\n${stderr}`));
    });
  });
  return {
    proc,
    info,
    stderr: () => stderr,
    stop() {
      try {
        proc.kill("SIGTERM");
      } catch {}
    },
  };
}

async function startNativeQuicPeer(serverInfo) {
  const proc = spawn(
    SERVER_BIN,
    [
      "--native-peer",
      "--quic-port",
      serverInfo.QUIC_PORT,
      "--cert-sha256",
      serverInfo.WIRE_CERT_SHA256,
      "--token",
      serverInfo.SYNC_TOKEN,
      "--room",
      serverInfo.ROOM_NAME,
      "--peer-id",
      "301",
      "--peer-name",
      "NativeRust",
    ],
    { cwd: REPO_ROOT, stdio: ["pipe", "pipe", "pipe"] },
  );
  let stderr = "";
  proc.stderr.on("data", (d) => {
    stderr += d.toString("utf8");
  });
  const lineQueue = [];
  let lineWaiter = null;
  let buf = "";
  proc.stdout.on("data", (chunk) => {
    buf += chunk.toString("utf8");
    const lines = buf.split("\n");
    buf = lines.pop() || "";
    for (const raw of lines) {
      const line = raw.trim();
      if (!line) continue;
      if (lineWaiter) {
        const w = lineWaiter;
        lineWaiter = null;
        w(line);
      } else {
        lineQueue.push(line);
      }
    }
  });
  const nextLine = (timeoutMs = 10_000) => {
    if (lineQueue.length > 0) return Promise.resolve(lineQueue.shift());
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        lineWaiter = null;
        reject(new Error(`Native peer timed out waiting for output. stderr:\n${stderr}`));
      }, timeoutMs);
      lineWaiter = (line) => {
        clearTimeout(timer);
        resolve(line);
      };
    });
  };
  const ready = await nextLine(12_000);
  assert(ready.startsWith("PEER_READY"), `Unexpected native peer startup line: ${ready}`);

  return {
    proc,
    async cmd(line) {
      proc.stdin.write(`${line}\n`);
      return nextLine(8_000);
    },
    async state() {
      const line = await this.cmd("STATE");
      assert(line.startsWith("STATE "), `Unexpected STATE line: ${line}`);
      return line;
    },
    async stop() {
      try {
        proc.stdin.write("QUIT\n");
      } catch {}
      await sleep(100);
      try {
        proc.kill("SIGTERM");
      } catch {}
    },
  };
}

function sendCrossOriginCsrfPost(httpsOrigin) {
  return new Promise((resolve, reject) => {
    const url = new URL("/rooms/update-title", httpsOrigin);
    const body = "title=CsrfBlockedAttempt";
    const req = https.request(
      url,
      {
        method: "POST",
        rejectUnauthorized: false,
        headers: {
          "content-type": "application/x-www-form-urlencoded",
          "content-length": Buffer.byteLength(body),
          origin: "https://evil.example",
          "sec-fetch-site": "cross-site",
        },
      },
      (res) => {
        res.resume();
        res.on("end", () => resolve(res.statusCode));
      },
    );
    req.on("error", reject);
    req.write(body);
    req.end();
  });
}

function sendCrossOriginWssUpgrade(wssUrl) {
  return new Promise((resolve, reject) => {
    const u = new URL(wssUrl.replace(/^wss:/, "https:"));
    const req = https.request(
      u,
      {
        method: "GET",
        rejectUnauthorized: false,
        headers: {
          Connection: "Upgrade",
          Upgrade: "websocket",
          "Sec-WebSocket-Version": "13",
          "Sec-WebSocket-Key": crypto.randomBytes(16).toString("base64"),
          Origin: "https://evil.example",
        },
      },
      (res) => {
        res.resume();
        res.on("end", () => resolve(res.statusCode));
      },
    );
    req.on("upgrade", (_res, socket) => {
      socket.destroy();
      resolve(101);
    });
    req.on("error", reject);
    req.end();
  });
}

async function saveScreenshot(cdp, dir, name) {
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

async function main() {
  const { rebuild, screenshotDir } = parseArgs(process.argv.slice(2));
  const chromeBin = findChromeBinary();
  ensureBuilt(rebuild);
  const runT0 = Date.now();
  const dt = () => `+${((Date.now() - runT0) / 1000).toFixed(2)}s`;

  console.log(`==> [${dt()}] Launching studio-sync-server + Headless Chrome (${chromeBin})...`);
  const server = await startStudioSyncServer();
  const { HTTP_ORIGIN, HTTPS_ORIGIN, LIVE_DSD_URL, WSS_URL, SYNC_TOKEN } = server.info;
  const studioOrigin = HTTP_ORIGIN || HTTPS_ORIGIN;
  console.log(`    Studio Origin  : ${studioOrigin}`);
  console.log(`    HTTPS/2 Origin : ${HTTPS_ORIGIN}`);
  console.log(`    0-JS Live DSD  : ${LIVE_DSD_URL}`);
  console.log(`    WSS Sync Wire  : ${WSS_URL}`);
  console.log(`    QUIC Port      : ${server.info.QUIC_PORT}`);

  const nativePeer = await startNativeQuicPeer(server.info);
  const httpsSpki = computeSpkiPinFromCertHex(server.info.HTTPS_CERT_DER_HEX);
  const chrome = await launchChrome(chromeBin, [httpsSpki]);

  try {
    // 1. Open Tab 1 (Alice WASM) and Tab 2 (Bob WASM) over real loopback TLS WSS
    const tab1 = await openTab(chrome.debugPort, chrome.browserCdp, "Tab1-Alice");
    const tab2 = await openTab(chrome.debugPort, chrome.browserCdp, "Tab2-Bob");

    const url1 = `${studioOrigin}/?app=studio&ws=off&sync=${encodeURIComponent(WSS_URL)}&sync_token=${encodeURIComponent(SYNC_TOKEN)}&peer=Alice&peer_id=11`;
    const url2 = `${studioOrigin}/?app=studio&ws=off&sync=${encodeURIComponent(WSS_URL)}&sync_token=${encodeURIComponent(SYNC_TOKEN)}&peer=Bob&peer_id=22`;

    console.log(`==> [${dt()}] [1/6] Booting Tab 1 (Alice) & Tab 2 (Bob) Browser WASM over TLS WSS...`);
    await tab1.cdp.send("Page.navigate", { url: url1 });
    await tab2.cdp.send("Page.navigate", { url: url2 });

    for (const [label, tab] of [
      ["Tab1", tab1],
      ["Tab2", tab2],
    ]) {
      try {
        await waitFor(`${label} connected with 3 online peers (Alice, Bob, NativeRust)`, async () => {
          return evalJs(
            tab.cdp,
            `(() => {
              const st = document.querySelector('[data-testid="collab-room-status"]')?.textContent?.trim();
              const cnt = document.querySelector('[data-testid="collab-online-count"]')?.textContent?.trim();
              return st === "Live" && cnt === "3 online";
            })()`,
          );
        });
      } catch (err) {
        const diag = await evalJs(
          tab.cdp,
          `({
            st: document.querySelector('[data-testid="collab-room-status"]')?.textContent?.trim() ?? null,
            cnt: document.querySelector('[data-testid="collab-online-count"]')?.textContent?.trim() ?? null,
            roster: document.querySelector('[data-testid="collab-peer-roster"]')?.textContent?.trim() ?? null,
            bodyLen: document.body?.innerHTML?.length ?? 0,
            href: location.href,
          })`,
        ).catch((e) => ({ evalErr: String(e) }));
        const natSt = await nativePeer.state().catch((e) => String(e));
        throw new Error(
          `${err.message}\n  ${label} diag=${JSON.stringify(diag)}\n  tab1.errors=${JSON.stringify(tab1.errors)}\n  tab2.errors=${JSON.stringify(tab2.errors)}\n  native=${natSt}\n  server.stderr=${server.stderr()}`,
        );
      }
    }
    console.log("    PASS: Tab 1 (Alice), Tab 2 (Bob), and Native Rust QUIC peer all connected (3 online).");

    // 2. Open Tab 3 with JavaScript DISABLED via CDP and navigate to HTTP/2 DSD endpoint!
    console.log(`==> [${dt()}] [2/6] Opening Tab 3 with JavaScript DISABLED over real TLS HTTP/2 DSD...`);
    const tab3 = await openTab(chrome.debugPort, chrome.browserCdp, "Tab3-ZeroJS-H2");
    await tab3.cdp.send("Emulation.setScriptExecutionDisabled", { value: true });

    let liveRespProtocol = null;
    let liveRespStatus = null;
    let formPostStatus = null;
    let mainFrameNavCount = 0;
    let mainFrameId = null;

    tab3.cdp.on("Network.responseReceived", (ev) => {
      const u = ev.response?.url || "";
      if (u.endsWith("/rooms/live")) {
        liveRespProtocol = ev.response.protocol;
        liveRespStatus = ev.response.status;
      } else if (u.includes("/rooms/update-title")) {
        formPostStatus = ev.response.status;
      }
    });
    tab3.cdp.on("Page.frameNavigated", (ev) => {
      if (!ev.frame?.parentId) {
        mainFrameId = ev.frame.id;
        mainFrameNavCount += 1;
      }
    });

    await tab3.cdp.send("Page.navigate", { url: LIVE_DSD_URL });
    const dsdInitial = await waitFor("Tab 3 0-JS HTTP/2 DSD shadow DOM ready", async () => {
      const snap = await inspectZeroJsDom(tab3.cdp);
      return snap.hasShadowRoot && snap.hasSinkIframe && snap.titleInputNodeId && snap.titleSubmitNodeId
        ? snap
        : null;
    });
    assert(liveRespStatus === 200, `Expected HTTP 200 for /rooms/live, got ${liveRespStatus}`);
    assert(liveRespProtocol === "h2", `Expected HTTP/2 (h2) for /rooms/live, got ${liveRespProtocol}`);
    assert(!dsdInitial.hasScriptTag, "0-JS DSD document MUST contain zero <script> tags");
    assert(
      dsdInitial.latestText.includes("3 online"),
      `Expected Tab 3 DSD to show 3 online peers, got: ${dsdInitial.latestText}`,
    );
    console.log(
      `    PASS: Tab 3 loaded over HTTP/2 (${liveRespProtocol}) with JS disabled, DSD shadowroot=open, iframe nv-sink present, 0 <script> tags.`,
    );

    // 3. Bidirectional 3-tier edits: Tab 1 (WASM) -> Tab 2 (WASM) + Native QUIC + Tab 3 (0-JS DSD), then Native -> All!
    console.log(`==> [${dt()}] [3/6] Verifying live 3-tier CRDT convergence (WASM <-> Native QUIC <-> 0-JS HTTP/2 DSD)...`);
    await typeIntoTestId(tab1.cdp, "collab-title-input", "Three-Tier Live Sync");
    await clickTestId(tab1.cdp, "collab-title-save");
    await typeIntoTestId(tab1.cdp, "collab-note-input", "From WASM Tab 1");
    await clickTestId(tab1.cdp, "collab-note-add");

    await waitFor("Tab 2 WASM sees Tab 1 edits", () =>
      evalJs(
        tab2.cdp,
        `(() => {
          const t = document.querySelector('[data-testid="collab-title-value"]')?.textContent || "";
          const n = document.querySelector('[data-testid="collab-notes-list"]')?.textContent || "";
          return t.includes("Three-Tier Live Sync") && n.includes("From WASM Tab 1");
        })()`,
      ),
    );
    await waitFor("Native QUIC peer sees Tab 1 edits", async () => {
      const st = await nativePeer.state();
      return st.includes("title=Three-Tier Live Sync") && st.includes("From WASM Tab 1");
    });
    const dsdAfterWasm = await waitFor("Tab 3 0-JS DSD streams Tab 1 edits live", async () => {
      const snap = await inspectZeroJsDom(tab3.cdp);
      return snap.latestText.includes("Three-Tier Live Sync") && snap.latestText.includes("From WASM Tab 1")
        ? snap
        : null;
    });
    assert(
      dsdAfterWasm.latestBox && dsdAfterWasm.latestBox.width > 0 && dsdAfterWasm.latestBox.height > 0,
      `Tab 3 live DSD output slot must have non-zero box: ${JSON.stringify(dsdAfterWasm.latestBox)}`,
    );
    assert(
      dsdAfterWasm.supersededVisibleCount === 0,
      `Superseded DSD slots must be hidden via :has(~ ...), found ${dsdAfterWasm.supersededVisibleCount} visible`,
    );

    // Native Rust QUIC peer edits -> Tab 1, Tab 2, Tab 3 all converge!
    assert((await nativePeer.cmd("SET_TITLE Native QUIC Sync")).startsWith("OK"));
    assert((await nativePeer.cmd("ADD_NOTE From Native QUIC")).startsWith("OK"));

    for (const [label, tab] of [
      ["Tab1", tab1],
      ["Tab2", tab2],
    ]) {
      await waitFor(`${label} WASM sees Native QUIC edits`, () =>
        evalJs(
          tab.cdp,
          `(() => {
            const t = document.querySelector('[data-testid="collab-title-value"]')?.textContent || "";
            const n = document.querySelector('[data-testid="collab-notes-list"]')?.textContent || "";
            return t.includes("Native QUIC Sync") && n.includes("From Native QUIC");
          })()`,
        ),
      );
    }
    await waitFor("Tab 3 0-JS DSD streams Native QUIC edits live", async () => {
      const snap = await inspectZeroJsDom(tab3.cdp);
      return snap.latestText.includes("Native QUIC Sync") && snap.latestText.includes("From Native QUIC");
    });
    console.log("    PASS: Bidirectional edits converged live across Tab 1, Tab 2, Native QUIC, and Tab 3 (0-JS DSD).");

    // 4. Live Remote Cursor Overlay + getBoundingClientRect() + 30 Hz 0-JS Cursor Guard + Screenshots!
    console.log(`==> [${dt()}] [4/6] Testing live remote cursors, getBoundingClientRect(), & 30 Hz 0-JS DSD cursor guard...`);
    const targetX1 = 420;
    const targetY1 = 310;
    const targetX2 = 640;
    const targetY2 = 380;

    await tab1.cdp.send("Input.dispatchMouseEvent", {
      type: "mouseMoved",
      x: targetX1,
      y: targetY1,
      buttons: 0,
    });
    await tab2.cdp.send("Input.dispatchMouseEvent", {
      type: "mouseMoved",
      x: targetX2,
      y: targetY2,
      buttons: 0,
    });

    const rectInTab2 = await waitFor("Tab 2 renders Alice's cursor at (420, 310)", () =>
      evalJs(
        tab2.cdp,
        `(() => {
          const el = document.querySelector('[data-testid="remote-cursor-11"]');
          if (!el) return null;
          const r = el.getBoundingClientRect();
          if (!(r.width > 0 && r.height > 0)) return null;
          if (Math.abs(r.left - ${targetX1}) > 4 || Math.abs(r.top - ${targetY1}) > 4) return null;
          return { left: r.left, top: r.top, width: r.width, height: r.height, text: el.textContent };
        })()`,
      ),
    );
    assert(
      Math.abs(rectInTab2.left - targetX1) <= 4 && Math.abs(rectInTab2.top - targetY1) <= 4,
      `Tab 2 remote cursor rect mismatch: expected (${targetX1}, ${targetY1}), got ${JSON.stringify(rectInTab2)}`,
    );

    // P1-2: Remote cursor pills must have `pointer-events: none` and pass clicks/hover straight through!
    const cursorPassThrough = await evalJs(
      tab2.cdp,
      `(() => {
        const el = document.querySelector('[data-testid="remote-cursor-11"]');
        if (!el) return null;
        const r = el.getBoundingClientRect();
        const pe = getComputedStyle(el).pointerEvents;
        const hit = document.elementFromPoint(r.left + Math.min(8, r.width / 2), r.top + Math.min(8, r.height / 2));
        return {
          pointerEvents: pe,
          intercepted: Boolean(hit && (hit === el || el.contains(hit))),
          hitTag: hit ? hit.tagName : null,
        };
      })()`,
    );
    assert(
      cursorPassThrough && cursorPassThrough.pointerEvents === "none" && !cursorPassThrough.intercepted,
      `Remote cursor pill must pass pointer events through, got ${JSON.stringify(cursorPassThrough)}`,
    );

    const rectInTab1 = await waitFor("Tab 1 renders Bob's cursor at (640, 380)", () =>
      evalJs(
        tab1.cdp,
        `(() => {
          const el = document.querySelector('[data-testid="remote-cursor-22"]');
          if (!el) return null;
          const r = el.getBoundingClientRect();
          if (!(r.width > 0 && r.height > 0)) return null;
          if (Math.abs(r.left - ${targetX2}) > 4 || Math.abs(r.top - ${targetY2}) > 4) return null;
          return { left: r.left, top: r.top, width: r.width, height: r.height, text: el.textContent };
        })()`,
      ),
    );
    assert(
      Math.abs(rectInTab1.left - targetX2) <= 4 && Math.abs(rectInTab1.top - targetY2) <= 4,
      `Tab 1 remote cursor rect mismatch: expected (${targetX2}, ${targetY2}), got ${JSON.stringify(rectInTab1)}`,
    );

    await waitFor("Native QUIC peer receives remote cursors", async () => {
      const st = await nativePeer.state();
      return st.includes("11:420.0,310.0") && st.includes("22:640.0,380.0");
    });

    await saveScreenshot(tab1.cdp, screenshotDir, "studio-tab1-multiplayer-desktop.png");
    {
      const { root } = await tab3.cdp.send("DOM.getDocument", { depth: -1, pierce: true });
      let rootNodeId = null;
      walkDomNodes(root, (n) => {
        if (!rootNodeId && getAttr(n, "data-testid") === "studio-live-room-root") {
          rootNodeId = n.nodeId;
        }
      });
      assert(rootNodeId, "Tab 3 missing studio-live-room-root");
      const { model } = await tab3.cdp.send("DOM.getBoxModel", { nodeId: rootNodeId });
      assert(
        model.height >= 850,
        `Tab 3 studio-live-room-root must fill the 860px viewport height (no bottom white band), got ${model.width}x${model.height}`,
      );
    }
    await saveScreenshot(tab3.cdp, screenshotDir, "studio-tab3-zerojs-dsd.png");

    // 30 Hz pointer burst in Tab 1 -> Tab 2 follows smoothly with 0 CSS rule leaks, Tab 3 gets 0 DSD slots!
    await sleep(150);
    const rulesBeforeBurst = await evalJs(tab2.cdp, `window.__nvController.stylesheet_rule_count()`);
    assert(
      typeof rulesBeforeBurst === "number" && rulesBeforeBurst > 0,
      `Expected positive stylesheet_rule_count(), got ${rulesBeforeBurst}`,
    );
    const dsdBeforeBurst = await inspectZeroJsDom(tab3.cdp);
    for (let step = 1; step <= 20; step++) {
      const bx = 300 + step * 18;
      const by = 260 + step * 9;
      await tab1.cdp.send("Input.dispatchMouseEvent", {
        type: "mouseMoved",
        x: bx,
        y: by,
        buttons: 0,
      });
      await sleep(33);
    }
    const finalBurstX = 300 + 20 * 18;
    const finalBurstY = 260 + 20 * 9;
    await waitFor(`Tab 2 cursor follows 30 Hz burst to (${finalBurstX}, ${finalBurstY})`, () =>
      evalJs(
        tab2.cdp,
        `(() => {
          const el = document.querySelector('[data-testid="remote-cursor-11"]');
          if (!el) return false;
          const r = el.getBoundingClientRect();
          return Math.abs(r.left - ${finalBurstX}) <= 4 && Math.abs(r.top - ${finalBurstY}) <= 4;
        })()`,
      ),
    );
    await sleep(200);
    const rulesAfterBurst = await evalJs(tab2.cdp, `window.__nvController.stylesheet_rule_count()`);
    assert(
      rulesAfterBurst === rulesBeforeBurst,
      `30 Hz remote cursor moves leaked dynamic CSS rules: ${rulesBeforeBurst} -> ${rulesAfterBurst}`,
    );
    const dsdAfterBurst = await inspectZeroJsDom(tab3.cdp);
    assert(
      dsdAfterBurst.outputSlotCount === dsdBeforeBurst.outputSlotCount,
      `0-JS DSD cursor guard violated! Slots grew from ${dsdBeforeBurst.outputSlotCount} to ${dsdAfterBurst.outputSlotCount} during 30 Hz pointer burst`,
    );
    console.log(
      `    PASS: Cursors matched getBoundingClientRect() <=4px, passed elementFromPoint through, leaked 0 CSS rules (${rulesAfterBurst}), and caused 0 DSD updates on Tab 3 (slots=${dsdAfterBurst.outputSlotCount}).`,
    );

    // 5. Tab 3 zero-JS <form target="nv-sink"> submit -> HTTP 204, 0 reload, CSRF 403, CSWSH 403, HTTP static isolation!
    console.log(`==> [${dt()}] [5/6] Submitting 0-JS <form target='nv-sink'> in Tab 3 (204, 0 reload, CSRF/CSWSH 403)...`);
    const csrfStatus = await sendCrossOriginCsrfPost(HTTPS_ORIGIN);
    assert(csrfStatus === 403, `Expected cross-origin CSRF POST -> 403 Forbidden, got ${csrfStatus}`);
    const cswshStatus = await sendCrossOriginWssUpgrade(WSS_URL);
    assert(cswshStatus === 403, `Expected cross-origin WSS CSWSH upgrade -> 403 Forbidden, got ${cswshStatus}`);
    if (HTTP_ORIGIN) {
      const plainLiveRes = await fetch(`${HTTP_ORIGIN}/rooms/live`);
      assert(
        plainLiveRes.status === 404,
        `Plaintext HTTP static listener must not expose /rooms/live (expected 404, got ${plainLiveRes.status})`,
      );
    }

    const navBeforeSubmit = mainFrameNavCount;
    const dsdSnapForForm = await inspectZeroJsDom(tab3.cdp);
    assert(dsdSnapForForm.titleInputNodeId && dsdSnapForForm.titleSubmitNodeId, "Missing DSD form controls");
    await tab3.cdp.send("DOM.focus", { nodeId: dsdSnapForForm.titleInputNodeId });
    await tab3.cdp.send("Input.insertText", { text: "ZeroJS Form 204 Title" });
    await clickNodeIdViaCdp(tab3.cdp, dsdSnapForForm.titleSubmitNodeId);

    await waitFor("0-JS form POST returns HTTP 204 No Content", () => formPostStatus === 204);
    assert(
      mainFrameNavCount === navBeforeSubmit,
      `0-JS target='nv-sink' form must NOT reload main frame (navs: ${navBeforeSubmit} -> ${mainFrameNavCount})`,
    );
    await waitFor("Tab 3 0-JS DSD updates live with ZeroJS Form 204 Title", async () => {
      const snap = await inspectZeroJsDom(tab3.cdp);
      return snap.latestText.includes("ZeroJS Form 204 Title");
    });
    await waitFor("Tab 1 WASM sees 0-JS form mutation live", () =>
      evalJs(
        tab1.cdp,
        `(document.querySelector('[data-testid="collab-title-value"]')?.textContent || "").includes("ZeroJS Form 204 Title")`,
      ),
    );
    await waitFor("Native QUIC peer sees 0-JS form mutation live", async () => {
      const st = await nativePeer.state();
      return st.includes("title=ZeroJS Form 204 Title");
    });
    console.log("    PASS: Cross-origin CSRF rejected (403); 0-JS form POST returned 204 with 0 reloads and propagated to Tab 1 + Native QUIC.");

    // 6a. Close Tab 2 -> immediate ghost cursor eviction + online count decrement (NOT waiting for TTL!)
    console.log(`==> [${dt()}] [6/6] Testing instant Tab 2 close ghost-cursor eviction & Tab 1 offline/reconnect SyncDigest...`);
    const closeStart = Date.now();
    await chrome.browserCdp.send("Target.closeTarget", { targetId: tab2.targetId });
    tab2.cdp.close();

    await waitFor(
      "Tab 1 immediately evicts Bob's cursor and drops to 2 online",
      () =>
        evalJs(
          tab1.cdp,
          `(() => {
            const cur = document.querySelector('[data-testid="remote-cursor-22"]');
            const cnt = document.querySelector('[data-testid="collab-online-count"]')?.textContent?.trim();
            return !cur && cnt === "2 online";
          })()`,
        ),
      2_500,
      30,
    );
    const evictMs = Date.now() - closeStart;
    assert(evictMs < 2_500, `Ghost cursor eviction took too long (${evictMs} ms; expected reliable PeerLeft)`);
    console.log(`    PASS: Closing Tab 2 evicted ghost cursor & decremented online count in ${evictMs} ms.`);

    // 6b. Tab 1 offline disconnect + concurrent offline edits + reconnect SyncDigest convergence!
    await clickTestId(tab1.cdp, "sync-toggle-offline");
    await waitFor("Tab 1 transitions to Offline", () =>
      evalJs(
        tab1.cdp,
        `document.querySelector('[data-testid="collab-room-status"]')?.textContent?.trim() === "Offline"`,
      ),
    );

    // Local offline edit in Tab 1 (0ms local optimistic write) + concurrent Native QUIC edit!
    await typeIntoTestId(tab1.cdp, "collab-note-input", "Offline Tab1 Edit");
    await clickTestId(tab1.cdp, "collab-note-add");
    await waitFor("Tab 1 optimistically renders offline note locally", () =>
      evalJs(
        tab1.cdp,
        `(document.querySelector('[data-testid="collab-notes-list"]')?.textContent || "").includes("Offline Tab1 Edit")`,
      ),
    );

    assert((await nativePeer.cmd("ADD_NOTE Concurrent Native Edit")).startsWith("OK"));
    await sleep(200);
    const nativeWhileOffline = await nativePeer.state();
    assert(
      !nativeWhileOffline.includes("Offline Tab1 Edit"),
      "Native peer must NOT see Tab 1's offline edit before reconnect",
    );

    // Reconnect Tab 1 -> JoinRoom + SyncDigest anti-entropy catches up both sides bit-identically!
    await clickTestId(tab1.cdp, "sync-toggle-offline");
    await waitFor("Tab 1 reconnects to Live", () =>
      evalJs(
        tab1.cdp,
        `document.querySelector('[data-testid="collab-room-status"]')?.textContent?.trim() === "Live"`,
      ),
    );

    await waitFor("Tab 1 converges with BOTH offline & concurrent notes", () =>
      evalJs(
        tab1.cdp,
        `(() => {
          const txt = document.querySelector('[data-testid="collab-notes-list"]')?.textContent || "";
          return txt.includes("Offline Tab1 Edit") && txt.includes("Concurrent Native Edit");
        })()`,
      ),
    );
    await waitFor("Native QUIC peer converges with BOTH notes", async () => {
      const st = await nativePeer.state();
      return st.includes("Offline Tab1 Edit") && st.includes("Concurrent Native Edit");
    });
    await waitFor("Tab 3 0-JS HTTP/2 DSD converges with BOTH notes", async () => {
      const snap = await inspectZeroJsDom(tab3.cdp);
      return snap.latestText.includes("Offline Tab1 Edit") && snap.latestText.includes("Concurrent Native Edit");
    });

    // 6c. P1-5: `?wt=` URL without `?sync=` must skip snapshot restore AND preserve a real persisted localStorage Studio snapshot!
    const tabWt = await openTab(chrome.debugPort, chrome.browserCdp, "Tab4-WtPreserve");
    await tabWt.cdp.send("Page.navigate", { url: `${studioOrigin}/?app=studio&ws=off` });
    await waitFor("Tab4 standalone Studio mounted", () =>
      evalJs(tabWt.cdp, `Boolean(document.querySelector('[data-testid="toggle-xray"]'))`),
    );
    await clickTestId(tabWt.cdp, "toggle-xray");
    const seeded = await waitFor("Tab4 persists real Studio v4 snapshot + state", () =>
      evalJs(
        tabWt.cdp,
        `(() => {
          const snap = localStorage.getItem("nv:snap:studio:v4");
          const state = localStorage.getItem("nv:state:studio:v4");
          return snap && state ? { snap, state } : null;
        })()`,
      ),
    );
    const wtOnlyUrl = `${studioOrigin}/?app=studio&ws=off&wt=${encodeURIComponent(server.info.WT_URL)}&sync_token=${encodeURIComponent(SYNC_TOKEN)}&peer=WtProbe&peer_id=44`;
    await tabWt.cdp.send("Page.navigate", { url: wtOnlyUrl });
    await waitFor("Tab4 ?wt= Studio WASM mounted", () =>
      evalJs(tabWt.cdp, `Boolean(document.querySelector('[data-testid="workspace-root"]'))`),
    );
    const wtCheck = await evalJs(
      tabWt.cdp,
      `({
        restored: document.getElementById("app")?.dataset?.nvRestored ?? null,
        snap: localStorage.getItem("nv:snap:studio:v4"),
        state: localStorage.getItem("nv:state:studio:v4"),
      })`,
    );
    assert(
      wtCheck.restored !== "1" && wtCheck.snap === seeded.snap && wtCheck.state === seeded.state,
      `?wt= session must skip snapshot restore and preserve localStorage snapshot, got restored=${wtCheck.restored}, snapSame=${wtCheck.snap === seeded.snap}, stateSame=${wtCheck.state === seeded.state}`,
    );
    await chrome.browserCdp.send("Target.closeTarget", { targetId: tabWt.targetId });
    tabWt.cdp.close();

    assert(tab1.errors.length === 0, `Tab 1 JS/console errors: ${tab1.errors.join("; ")}`);
    assert(tab2.errors.length === 0, `Tab 2 JS/console errors: ${tab2.errors.join("; ")}`);
    assert(tab3.errors.length === 0, `Tab 3 errors: ${tab3.errors.join("; ")}`);

    console.log("    PASS: Tab 1 offline edits + concurrent Native edits converged bit-identically across all 3 tiers, and ?wt= preserved single-user snapshots!");
    console.log("\nALL 6 THREE-TIER STUDIO SYNC E2E SUITES PASSED!");
  } finally {
    await nativePeer.stop();
    await chrome.stop();
    server.stop();
  }
}

main().catch((err) => {
  console.error(`\n[studio-sync-3tier-e2e] FAILED: ${err.stack || err}`);
  process.exit(1);
});
