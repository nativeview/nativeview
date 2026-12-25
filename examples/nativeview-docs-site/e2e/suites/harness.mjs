import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import os from "node:os";
import { spawn, spawnSync } from "node:child_process";

const MIME_TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "application/javascript; charset=utf-8",
  ".mjs": "application/javascript; charset=utf-8",
  ".wasm": "application/wasm",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".xml": "application/xml; charset=utf-8",
  ".png": "image/png",
  ".svg": "image/svg+xml",
  ".nv-idx": "application/octet-stream",
};

export function parseArgs(argv) {
  let distDir = "/tmp/nv-site-dist";
  let shotsDir = "/tmp/nv-landing-shots";
  let basePath = "";
  let allowExampleFallback = process.env.NV_E2E_ALLOW_FALLBACK === "1";
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--allow-example-fallback") {
      allowExampleFallback = true;
    } else if (arg === "--shots-dir") {
      shotsDir = argv[++i];
    } else if (arg === "--base-path") {
      basePath = argv[++i] || "";
    } else if (!arg.startsWith("-")) {
      distDir = arg;
    } else {
      throw new Error(`Unknown flag: ${arg}`);
    }
  }
  basePath = basePath.trim().replace(/^\/+|\/+$/g, "");
  basePath = basePath ? `/${basePath}` : "";
  return { distDir: path.resolve(distDir), shotsDir: path.resolve(shotsDir), basePath, allowExampleFallback };
}

export function findChromeBinary() {
  const candidates = [
    process.env.NV_CHROME_BIN,
    process.env.CHROME_BIN,
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/Applications/Google Chrome Canary.app/Contents/MacOS/Google Chrome Canary",
    "/usr/bin/google-chrome",
    "/usr/bin/google-chrome-stable",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
  ].filter(Boolean);

  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) return candidate;
  }
  for (const cmd of ["google-chrome", "chromium", "chromium-browser"]) {
    const res = spawnSync("which", [cmd], { encoding: "utf8" });
    if (res.status === 0 && res.stdout.trim()) return res.stdout.trim();
  }
  throw new Error("Chrome/Chromium binary not found. Set NV_CHROME_BIN or install Chrome.");
}

export function startStaticServer(rootDir, basePath) {
  return new Promise((resolve, reject) => {
    const server = http.createServer((req, res) => {
      const reqUrl = new URL(req.url || "/", "http://127.0.0.1");
      let reqPath = decodeURIComponent(reqUrl.pathname);
      if (basePath && reqPath.startsWith(basePath)) {
        reqPath = reqPath.slice(basePath.length) || "/";
      }
      const cleanRel = reqPath.replace(/^\/+/, "");
      const directPath = path.resolve(rootDir, cleanRel);
      if (!directPath.startsWith(rootDir)) {
        res.writeHead(403);
        res.end("Forbidden");
        return;
      }

      let chosen = null;
      let status = 200;
      if (fs.existsSync(directPath) && fs.statSync(directPath).isFile()) {
        chosen = directPath;
      } else {
        const indexCandidate = path.join(directPath, "index.html");
        if (fs.existsSync(indexCandidate) && fs.statSync(indexCandidate).isFile()) {
          chosen = indexCandidate;
        } else {
          const fallback404 = path.join(rootDir, "404.html");
          if (fs.existsSync(fallback404)) {
            chosen = fallback404;
            status = 404;
          }
        }
      }

      if (!chosen) {
        res.writeHead(404);
        res.end("Not Found");
        return;
      }
      const ext = path.extname(chosen).toLowerCase();
      res.writeHead(status, {
        "Content-Type": MIME_TYPES[ext] || "application/octet-stream",
        "Cache-Control": "no-store",
      });
      fs.createReadStream(chosen).pipe(res);
    });
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      resolve({ server, port: server.address().port });
    });
  });
}

/** `extraArgs`: more Chrome switches, e.g. `--use-fake-device-for-media-stream` for camera pages. */
export function launchHeadlessChrome(chromeBin, extraArgs = []) {
  return new Promise((resolve, reject) => {
    const userDataDir = fs.mkdtempSync(path.join(os.tmpdir(), "nv-docs-e2e-chrome-"));
    const args = [
      "--headless=new",
      "--remote-debugging-port=0",
      `--user-data-dir=${userDataDir}`,
      "--no-sandbox",
      "--disable-setuid-sandbox",
      "--disable-gpu",
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-background-networking",
      "--disable-extensions",
      "--mute-audio",
      "--window-size=1440,900",
      ...extraArgs,
      "about:blank",
    ];
    const proc = spawn(chromeBin, args, { stdio: ["ignore", "pipe", "pipe"] });
    let stderrBuf = "";
    let settled = false;
    const timer = setTimeout(() => {
      if (!settled) {
        settled = true;
        try { proc.kill("SIGKILL"); } catch {}
        reject(new Error(`Timed out waiting for Chrome DevTools.\nstderr:\n${stderrBuf}`));
      }
    }, 15000);

    proc.stderr.on("data", (chunk) => {
      stderrBuf += chunk.toString("utf8");
      const m = stderrBuf.match(/DevTools listening on (ws:\/\/127\.0\.0\.1:(\d+)\/devtools\/browser\/[^\s]+)/);
      if (m && !settled) {
        settled = true;
        clearTimeout(timer);
        resolve({ proc, userDataDir, debugPort: Number(m[2]) });
      }
    });
    proc.on("exit", (code, sig) => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        reject(new Error(`Chrome exited early (code=${code}, sig=${sig}).\nstderr:\n${stderrBuf}`));
      }
    });
  });
}

export class CdpSession {
  constructor(wsUrl) {
    this.wsUrl = wsUrl;
    this.nextId = 1;
    this.pending = new Map();
    this.consoleErrors = [];
    this.pageErrors = [];
    this.ws = null;
  }

  async connect() {
    await new Promise((resolve, reject) => {
      const ws = new WebSocket(this.wsUrl);
      this.ws = ws;
      ws.addEventListener("open", () => resolve());
      ws.addEventListener("error", (e) => reject(e));
      ws.addEventListener("message", (ev) => {
        const msg = JSON.parse(typeof ev.data === "string" ? ev.data : ev.data.toString());
        if (msg.id && this.pending.has(msg.id)) {
          const { resolve: res, reject: rej } = this.pending.get(msg.id);
          this.pending.delete(msg.id);
          if (msg.error) rej(new Error(`CDP ${msg.error.code}: ${msg.error.message}`));
          else res(msg.result);
        } else if (msg.method === "Runtime.consoleAPICalled") {
          if (msg.params?.type === "error") {
            const txt = (msg.params.args || []).map((a) => a.value ?? a.description ?? "").join(" ");
            this.consoleErrors.push(txt);
          }
        } else if (msg.method === "Runtime.exceptionThrown") {
          const d = msg.params?.exceptionDetails;
          this.pageErrors.push(d?.exception?.description || d?.text || "uncaught exception");
        }
      });
    });
    await this.send("Page.enable");
    await this.send("Runtime.enable");
    await this.send("DOM.enable");
    await this.send("Network.enable");
    // Pin the OS appearance: the hydrated docs follow `prefers-color-scheme` live.
    await this.send("Emulation.setEmulatedMedia", {
      features: [
        { name: "prefers-color-scheme", value: "dark" },
        { name: "prefers-contrast", value: "no-preference" },
      ],
    });
  }

  send(method, params = {}) {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }

  async eval(expression) {
    const res = await this.send("Runtime.evaluate", {
      expression,
      returnByValue: true,
      awaitPromise: true,
    });
    if (res.exceptionDetails) {
      throw new Error(
        `Page eval exception: ${res.exceptionDetails.exception?.description || res.exceptionDetails.text}`
      );
    }
    return res.result?.value;
  }

  async setViewport(width, height, mobile = false, scale = 1) {
    await this.send("Emulation.setDeviceMetricsOverride", {
      width,
      height,
      deviceScaleFactor: scale,
      mobile,
    });
  }

  async navigate(url) {
    const loaded = new Promise((resolve) => {
      const onMsg = (ev) => {
        const msg = JSON.parse(typeof ev.data === "string" ? ev.data : ev.data.toString());
        if (msg.method === "Page.loadEventFired") {
          this.ws.removeEventListener("message", onMsg);
          resolve();
        }
      };
      this.ws.addEventListener("message", onMsg);
    });
    await this.send("Page.navigate", { url });
    await Promise.race([
      loaded,
      new Promise((_, rej) => setTimeout(() => rej(new Error(`Timeout navigating to ${url}`)), 15000)),
    ]);
  }

  async waitFor(fnExpr, timeoutMs = 10000, label = "condition") {
    const start = Date.now();
    while (Date.now() - start < timeoutMs) {
      const ok = await this.eval(fnExpr);
      if (ok) return ok;
      await new Promise((r) => setTimeout(r, 50));
    }
    throw new Error(`Timed out after ${timeoutMs}ms waiting for ${label}`);
  }

  async capturePng(outPath) {
    const { data } = await this.send("Page.captureScreenshot", { format: "png" });
    fs.writeFileSync(outPath, Buffer.from(data, "base64"));
  }

  close() {
    try { this.ws?.close(); } catch {}
  }
}

export function assert(cond, msg) {
  if (!cond) throw new Error(`ASSERTION FAILED: ${msg}`);
}

export async function createPageCdp(debugPort) {
  const res = await fetch(`http://127.0.0.1:${debugPort}/json/new?about:blank`, { method: "PUT" });
  const target = await res.json();
  const cdp = new CdpSession(target.webSocketDebuggerUrl);
  await cdp.connect();
  return { cdp, targetId: target.id };
}

// Flex items must keep their content size: an element whose content overflows its own
// visible-overflow box was squeezed or collapsed by its container (e.g. a row-only
// `flex: 1 1 0%` cell stacked into a column, or scroll content shrunk instead of scrolling).
/** Follows the first link of the page to `route`. */
export async function followLink(cdp, route) {
  await cdp.eval(`(() => {
    const link = [...document.querySelectorAll("a[href]")]
      .find((a) => new URL(a.href).pathname.replace(/\\/$/, "").endsWith(${JSON.stringify(route)}));
    if (!link) throw new Error("no link to ${route} on " + location.pathname);
    link.click();
  })()`);
}

/** Opens or closes the workbench popover of the navbar, which holds the theme control. */
export async function setWorkbench(cdp, open) {
  const shown = `!!document.querySelector('[data-testid="docs-workbench-panel"]')`;
  if ((await cdp.eval(shown)) !== open) {
    await cdp.eval(`document.querySelector('[data-testid="docs-workbench-toggle"]').click()`);
    await cdp.waitFor(`${shown} === ${open}`, 4000, open ? "workbench opens" : "workbench closes");
  }
}

/** Chooses a theme mode (`system`, `light`, `dark`) the way a user does. */
export async function pickTheme(cdp, mode) {
  await setWorkbench(cdp, true);
  await cdp.eval(`document.querySelector('[data-testid="docs-theme-mode-option-${mode}"]').click()`);
  await setWorkbench(cdp, false);
}

export const COLLAPSED_JS = `((doc) => [...doc.querySelectorAll(".nv")].filter((el) => {
  const cs = doc.defaultView.getComputedStyle(el);
  return !el.classList.contains("nv-s") && cs.overflowY === "visible"
    && !/^(none|inline|contents|table)/.test(cs.display) && el.scrollHeight > el.clientHeight + 1;
}).slice(0, 6).map((el) => (el.dataset.testid || el.textContent.trim().slice(0, 40)) + " " + el.clientHeight + "<" + el.scrollHeight))`;
