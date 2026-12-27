import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import {
  CdpClient,
  capturePng,
  collectPageErrors,
  connectBrowser,
  evalJs,
  findChromeBinary,
  launchHeadlessChrome,
  pollUntil,
  setViewport,
  sleep,
  stopChrome,
  waitForTarget,
} from "../../../../scripts/e2e/chrome_cdp.mjs";

export { CdpClient, evalJs, findChromeBinary, sleep };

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

export function computeSpkiPinFromCertHex(derHex) {
  if (!derHex) return null;
  const x509 = new crypto.X509Certificate(Buffer.from(derHex, "hex"));
  const spkiDer = x509.publicKey.export({ type: "spki", format: "der" });
  return crypto.createHash("sha256").update(spkiDer).digest("base64");
}

export async function launchChrome(chromeBin, spkiPins = []) {
  const extraArgs = [
    "--disable-background-timer-throttling",
    "--disable-renderer-backgrounding",
    "--disable-backgrounding-occluded-windows",
  ];
  const validPins = spkiPins.filter(Boolean);
  if (validPins.length > 0) {
    extraArgs.push(`--ignore-certificate-errors-spki-list=${validPins.join(",")}`);
  } else {
    extraArgs.push("--ignore-certificate-errors", "--allow-insecure-localhost");
  }
  if (process.env.NV_CHROME_NETLOG) {
    extraArgs.push(`--log-net-log=${process.env.NV_CHROME_NETLOG}`);
  }

  const chrome = await launchHeadlessChrome(chromeBin, {
    profilePrefix: "nv-studio-sync-cdp-",
    windowSize: "1280,860",
    disableGpu: true,
    extraArgs,
  });
  const browserCdp = await connectBrowser(chrome, { defaultTimeoutMs: 15_000 });
  const handle = {
    ...chrome,
    browserCdp,
    stop: () => stopChrome(handle),
  };
  return handle;
}

export async function openTab(debugPort, browserCdp, label) {
  const { browserContextId } = await browserCdp.send("Target.createBrowserContext");
  const { targetId } = await browserCdp.send("Target.createTarget", {
    url: "about:blank",
    newWindow: true,
    browserContextId,
  });
  const match = await waitForTarget(debugPort, targetId, 8_000, 50);
  assert(match?.webSocketDebuggerUrl, `Failed to discover WS debugger URL for tab ${label}`);
  const cdp = new CdpClient(match.webSocketDebuggerUrl, { defaultTimeoutMs: 15_000 });
  await cdp.connect();
  const errors = [];
  await cdp.send("Page.enable");
  await cdp.send("DOM.enable");
  await cdp.send("Network.enable");
  await cdp.send("Runtime.enable");
  await setViewport(cdp, 1280, 860, false, 1);

  collectPageErrors(cdp, {
    onConsoleError: (txt) => errors.push(`console.error(${label}): ${txt}`),
    onPageError: (_txt, p) => errors.push(`exception(${label}): ${JSON.stringify(p.exceptionDetails?.text || p)}`),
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

export function waitFor(label, fn, timeoutMs = 12_000, intervalMs = 60) {
  return pollUntil(label, fn, { timeoutMs, intervalMs, swallowErrors: true });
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
  const outPath = path.join(dir, name);
  await capturePng(cdp, outPath, { fromSurface: true, optimizeForSpeed: true });
  console.log(`    [screenshot] ${outPath} (${Date.now() - t0} ms)`);
}
