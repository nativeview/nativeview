#!/usr/bin/env node
/**
 * Self-contained headless Chrome CDP E2E & visual QA harness for `examples/nativeview-docs-site`.
 *
 * Zero external npm dependencies: uses Node built-ins (`http`, `fs`, `path`, `os`, `child_process`,
 * global `WebSocket`, global `fetch`) + local Chrome/Chromium `--headless=new`.
 *
 * Usage:
 *   node examples/nativeview-docs-site/e2e/run.mjs [distDir] [--shots-dir /tmp/nv-docs-shots]
 *     [--base-path /prefix] [--allow-example-fallback]
 *
 * The `/examples/*` pages must boot the live WASM apps; `--allow-example-fallback` (or
 * `NV_E2E_ALLOW_FALLBACK=1`) accepts their bundle-less fallback cards (only for sites built with
 * `--skip-wasm`), and the final summary then says the live apps were NOT verified.
 */

import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import os from "node:os";
import { spawn, spawnSync } from "node:child_process";
import { runThemeScenarios } from "./theme.mjs";
import { runPass2Scenarios, realKey } from "./pass2.mjs";
import { runIslandScenarios } from "./islands.mjs";
import { runNativeControlsScenarios } from "./native_controls.mjs";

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

function parseArgs(argv) {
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

function findChromeBinary() {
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

function startStaticServer(rootDir, basePath) {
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

function launchHeadlessChrome(chromeBin) {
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

class CdpSession {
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

function assert(cond, msg) {
  if (!cond) throw new Error(`ASSERTION FAILED: ${msg}`);
}

async function createPageCdp(debugPort) {
  const res = await fetch(`http://127.0.0.1:${debugPort}/json/new?about:blank`, { method: "PUT" });
  const target = await res.json();
  const cdp = new CdpSession(target.webSocketDebuggerUrl);
  await cdp.connect();
  return { cdp, targetId: target.id };
}

// Flex items must keep their content size: an element whose content overflows its own
// visible-overflow box was squeezed or collapsed by its container (e.g. a row-only
// `flex: 1 1 0%` cell stacked into a column, or scroll content shrunk instead of scrolling).
const COLLAPSED_JS = `((doc) => [...doc.querySelectorAll(".nv")].filter((el) => {
  const cs = doc.defaultView.getComputedStyle(el);
  return !el.classList.contains("nv-s") && cs.overflowY === "visible"
    && !/^(none|inline|contents|table)/.test(cs.display) && el.scrollHeight > el.clientHeight + 1;
}).slice(0, 6).map((el) => (el.dataset.testid || el.textContent.trim().slice(0, 40)) + " " + el.clientHeight + "<" + el.scrollHeight))`;

async function run() {
  const { distDir, shotsDir, basePath, allowExampleFallback } = parseArgs(process.argv.slice(2));
  assert(fs.existsSync(path.join(distDir, "index.html")), `Missing ${distDir}/index.html`);
  fs.mkdirSync(shotsDir, { recursive: true });

  const chromeBin = findChromeBinary();
  const { server, port } = await startStaticServer(distDir, basePath);
  const origin = `http://127.0.0.1:${port}${basePath}`;
  const chrome = await launchHeadlessChrome(chromeBin);

  try {
    // -----------------------------------------------------------------------
    // 1. JS-DISABLED STATIC SSR VERIFICATION (/, /examples/, /docs/, /docs/guides/ui-components/)
    // -----------------------------------------------------------------------
    console.log("==> [1/5] Verifying JS-disabled static SSR on /, /examples/, /docs/, and /docs/guides/ui-components/...");
    const { cdp: ssrCdp } = await createPageCdp(chrome.debugPort);
    await ssrCdp.setViewport(1440, 900, false, 1);
    await ssrCdp.send("Emulation.setScriptExecutionDisabled", { value: true });

    // 1a. Landing Page (/) & Examples Gallery (/examples/)
    for (const [route, expectedH1] of [
      ["/", "Cross-platform UI in Rust"],
      ["/examples/", "Interactive Examples"],
    ]) {
      const resp = await fetch(`${origin}${route}`);
      assert(resp.status === 200, `Expected HTTP 200 for ${route}, got ${resp.status}`);
      const rawHtml = await resp.text();
      assert(!rawHtml.includes("nativeview_web_shell.js"), `SSR ${route} must NOT preload Studio WASM`);
      await ssrCdp.navigate(`${origin}${route}`);
      const info = await ssrCdp.eval(`(() => {
        const main = document.querySelector("main");
        const h1 = document.querySelector("h1");
        const root = document.querySelector('[data-testid="docs-root"]');
        const bg = root ? getComputedStyle(root).backgroundColor : getComputedStyle(document.body).backgroundColor;
        const sidebar = document.querySelector('[data-testid="docs-sidebar-desktop"]');
        return {
          hasMain: !!main,
          h1Text: h1 ? h1.textContent.trim() : "",
          proseLen: document.body.innerText.trim().length,
          bg,
          hasSidebar: !!sidebar,
          scrollOverflowX: document.documentElement.scrollWidth - window.innerWidth,
          hydrated: !!window.__NV_DOCS__,
        };
      })()`);
      assert(info.hasMain, `SSR ${route}: missing <main>`);
      assert(info.h1Text.includes(expectedH1), `SSR ${route}: expected H1 containing "${expectedH1}", got "${info.h1Text}"`);
      assert(info.proseLen > 300, `SSR ${route}: body prose too short (${info.proseLen})`);
      assert(info.bg === "rgb(9, 9, 11)", `SSR ${route}: expected #09090b bg, got ${info.bg}`);
      assert(!info.hasSidebar, `SSR ${route}: full-bleed page should not render docs sidebar`);
      assert(info.scrollOverflowX <= 2, `SSR ${route}: horizontal overflow (${info.scrollOverflowX}px)`);
      assert(!info.hydrated, `SSR ${route}: JS should be disabled`);
      console.log(`    ✓ SSR (JS off) ${route}: h1="${info.h1Text}", bg=${info.bg}, overflowX=${info.scrollOverflowX}px`);
    }

    // 1b. Docs Suite (/docs/, /docs/guides/ui-components/, /docs/guides/native-controls/)
    for (const route of ["/docs/", "/docs/guides/ui-components/", "/docs/guides/native-controls/"]) {
      const resp = await fetch(`${origin}${route}`);
      assert(resp.status === 200, `Expected HTTP 200 for ${route}, got ${resp.status}`);
      await ssrCdp.navigate(`${origin}${route}`);

      const info = await ssrCdp.eval(`(() => {
        const nav = document.querySelector("nav");
        const main = document.querySelector("main");
        const article = document.querySelector("article");
        const h1 = document.querySelector("h1");
        const code = document.querySelector("pre, code");
        const root = document.querySelector('[data-testid="docs-root"]');
        const bg = root ? getComputedStyle(root).backgroundColor : getComputedStyle(document.body).backgroundColor;
        const sidebar = document.querySelector('[data-testid="docs-sidebar-desktop"]');
        const toc = document.querySelector('[data-testid="docs-toc"]');
        return {
          hasNav: !!nav,
          hasMain: !!main,
          hasArticle: !!article,
          h1Text: h1 ? h1.textContent.trim() : "",
          hasCode: !!code,
          proseLen: document.body.innerText.trim().length,
          bg,
          sidebarW: sidebar ? sidebar.getBoundingClientRect().width : 0,
          mainW: main ? main.getBoundingClientRect().width : 0,
          tocW: toc ? toc.getBoundingClientRect().width : 0,
          hydrated: !!window.__NV_DOCS__,
          squeezed: ${COLLAPSED_JS}(document),
          docOverflowY: document.documentElement.scrollHeight - window.innerHeight,
          sidebarScrolls: (() => {
            const s = document.querySelector('[data-testid="docs-sidebar-scroll"]');
            return !!s && s.scrollHeight > s.clientHeight;
          })(),
        };
      })()`);
      assert(info.squeezed.length === 0, `SSR ${route}: elements squeezed below their content: ${info.squeezed.join(" | ")}`);
      assert(info.docOverflowY <= 1, `SSR ${route}: document vertical overflow ${info.docOverflowY}px (page scrolls besides the content pane)`);
      assert(info.sidebarScrolls, `SSR ${route}: desktop sidebar nav must overflow and scroll at 1440x900, not shrink to fit`);

      assert(info.hasNav, `SSR ${route}: missing <nav>`);
      assert(info.hasMain, `SSR ${route}: missing <main>`);
      assert(info.hasArticle, `SSR ${route}: missing <article>`);
      assert(info.h1Text.length > 0, `SSR ${route}: empty <h1>`);
      assert(info.hasCode, `SSR ${route}: missing code element`);
      assert(info.proseLen > 300, `SSR ${route}: prose too short (${info.proseLen})`);
      assert(info.bg === "rgb(9, 9, 11)", `SSR ${route}: expected #09090b bg, got ${info.bg}`);
      assert(info.sidebarW >= 240, `SSR ${route}: sidebar collapsed (${info.sidebarW}px)`);
      assert(info.mainW >= 500, `SSR ${route}: main column too narrow (${info.mainW}px)`);
      assert(info.tocW >= 200, `SSR ${route}: right TOC missing (${info.tocW}px)`);
      assert(!info.hydrated, `SSR ${route}: JS should be disabled`);
      console.log(
        `    ✓ SSR (JS off) ${route}: h1="${info.h1Text}", bg=${info.bg}, cols=${Math.round(info.sidebarW)}/${Math.round(info.mainW)}/${Math.round(info.tocW)}px`
      );
    }
    ssrCdp.close();

    // -----------------------------------------------------------------------
    // 2. JS-ENABLED HYDRATION ON LANDING (/), HERO TABS, THEME, ⌘K, DOCS & EXAMPLES GALLERY
    // -----------------------------------------------------------------------
    console.log("==> [2/5] Verifying Landing hydration, hero interactive tabs, theme toggle, ⌘K search, /docs/** & /examples/...");
    const { cdp } = await createPageCdp(chrome.debugPort);
    await cdp.setViewport(1440, 900, false, 1);

    const requestedUrls = [];
    cdp.ws.addEventListener("message", (ev) => {
      const msg = JSON.parse(typeof ev.data === "string" ? ev.data : ev.data.toString());
      if (msg.method === "Network.requestWillBeSent" && msg.params?.request?.url) {
        requestedUrls.push(msg.params.request.url);
      }
    });

    await cdp.send("Page.addScriptToEvaluateOnNewDocument", {
      source: `
        window.__SSR_CAPTURED_ROOT__ = null;
        window.__SSR_CAPTURED_H1__ = null;
        document.addEventListener("DOMContentLoaded", () => {
          window.__SSR_CAPTURED_ROOT__ = document.querySelector('#app [data-nv-id="1"]');
          window.__SSR_CAPTURED_H1__ = document.querySelector('#app h1');
        });
      `,
    });

    await cdp.navigate(`${origin}/`);
    await cdp.waitFor(`!!window.__NV_DOCS__ || !!window.__NV_DOCS_ERROR__`, 12000, "Landing WASM hydration");

    const hydrateInfo = await cdp.eval(`(() => {
      if (window.__NV_DOCS_ERROR__) return { error: window.__NV_DOCS_ERROR__ };
      const c = window.__NV_DOCS__;
      const rootAfter = document.querySelector('#app [data-nv-id="1"]');
      const h1After = document.querySelector('#app h1');
      return {
        hydrated: c.hydrated,
        adopted: c.adopted_nodes,
        mismatches: c.mismatches,
        replaced: c.replaced_nodes,
        seededRules: c.seeded_rules,
        route: c.current_route,
        darkMode: c.dark_mode,
        rootIdentityPreserved: window.__SSR_CAPTURED_ROOT__ !== null && window.__SSR_CAPTURED_ROOT__ === rootAfter,
        h1IdentityPreserved: window.__SSR_CAPTURED_H1__ !== null && window.__SSR_CAPTURED_H1__ === h1After,
      };
    })()`);

    assert(!hydrateInfo.error, `WASM hydration error: ${hydrateInfo.error}`);
    assert(hydrateInfo.hydrated === true, "expected hydrated=true");
    assert(hydrateInfo.adopted > 50, `expected adopted > 50, got ${hydrateInfo.adopted}`);
    assert(hydrateInfo.mismatches === 0, `expected 0 hydration mismatches on /, got ${hydrateInfo.mismatches}`);
    assert(hydrateInfo.replaced === 0, `expected 0 replaced nodes on /, got ${hydrateInfo.replaced}`);
    assert(hydrateInfo.rootIdentityPreserved, "Landing SSR root DOM identity was NOT preserved!");
    assert(hydrateInfo.h1IdentityPreserved, "Landing SSR <h1> DOM identity was NOT preserved!");
    assert(
      !requestedUrls.some((u) => u.includes("nativeview_web_shell")),
      `Landing page must NEVER download Studio WASM bundle! Requests: ${requestedUrls.join(", ")}`
    );
    console.log(
      `    ✓ Landing hydrated in-place: adopted=${hydrateInfo.adopted}, mismatches=0, domIdentityPreserved=true, studioWasmLazy=true`
    );

    // Screenshot 1: Landing Desktop Dark (1440x900)
    await cdp.capturePng(path.join(shotsDir, "landing-desktop-dark.png"));

    // Interactive Hero Preview Card checks (Live UI increment -> view! Code -> Binary IR -> Live UI)
    await cdp.eval(`document.querySelector('[data-testid="hero-live-inc"]').click()`);
    await cdp.waitFor(
      `document.querySelector('[data-testid="hero-live-count"]')?.textContent?.includes("Count: 4")`,
      4000,
      "hero live counter increment"
    );
    await cdp.eval(`document.querySelector('[data-testid="hero-tab-code"]').click()`);
    await cdp.waitFor(`!!document.querySelector('[data-testid="hero-panel-code"]')`, 4000, "hero view! Code tab");
    await cdp.eval(`document.querySelector('[data-testid="hero-tab-ir"]').click()`);
    await cdp.waitFor(
      `document.querySelector('[data-testid="hero-panel-ir"]')?.textContent?.includes("Count: 4")`,
      4000,
      "hero Binary IR live sync"
    );
    await cdp.eval(`document.querySelector('[data-testid="hero-tab-live"]').click()`);
    await cdp.waitFor(`!!document.querySelector('[data-testid="hero-panel-live"]')`, 4000, "hero Live UI restore");
    console.log("    ✓ Hero Preview Card tabs (Live UI -> view! Code -> Binary IR) verified");

    // Theme toggle Dark -> Light -> Screenshot 2 -> Dark
    await cdp.eval(`document.querySelector('[data-testid="docs-theme-mode-light"]').click()`);
    await cdp.waitFor(`window.__NV_DOCS__.dark_mode === false`, 4000, "light theme switch");
    const lightBg = await cdp.eval(`getComputedStyle(document.querySelector('[data-testid="docs-root"]')).backgroundColor`);
    // `Theme::preset(Polarity::Light, AppBrand::Docs).surface.canvas` (#f6f6f8).
    assert(lightBg === "rgb(246, 246, 248)", `Expected light canvas rgb(246, 246, 248), got ${lightBg}`);
    await cdp.capturePng(path.join(shotsDir, "landing-desktop-light.png"));
    console.log(`    ✓ Landing light mode verified (landing-desktop-light.png captured)`);

    await cdp.eval(`document.querySelector('[data-testid="docs-theme-mode-system"]').click()`);
    await cdp.waitFor(`window.__NV_DOCS__.dark_mode === true`, 4000, "dark theme restore");

    // Live Progress Teaser & L4 nativeview-charts Benchmark Explorer on `/`: verify SVG charts, Log10/Linear switch, category filter & Table view
    await cdp.eval(`document.querySelector('[data-testid="bench-controls-bar"]').scrollIntoView({ block: "start" })`);
    await new Promise((r) => setTimeout(r, 200));
    await cdp.waitFor(
      `!!document.querySelector('[data-testid="bench-latest-chart"] svg') && !!document.querySelector('[data-testid="landing-maturity-chart"] svg')`,
      4000,
      "benchmark and maturity nativeview-charts SVGs"
    );
    await cdp.capturePng(path.join(shotsDir, "landing-benchmarks.png"));

    await cdp.waitFor(
      `document.querySelector('[data-testid="bench-scale-badge"]')?.textContent?.includes("Log10")`,
      4000,
      "initial Log10 scale badge"
    );
    await cdp.eval(`document.querySelector('[data-testid="bench-log-scale"]').click()`);
    await cdp.waitFor(
      `document.querySelector('[data-testid="bench-scale-badge"]')?.textContent?.includes("Linear")`,
      4000,
      "benchmark Linear scale toggle"
    );
    await cdp.eval(`document.querySelector('[data-testid="bench-log-scale"]').click()`);
    await cdp.waitFor(
      `document.querySelector('[data-testid="bench-scale-badge"]')?.textContent?.includes("Log10")`,
      4000,
      "benchmark Log10 scale restore"
    );
    await cdp.eval(`document.querySelector('[data-testid="bench-filter-cxx-scene"]').click()`);
    await cdp.waitFor(
      `document.querySelector('[data-testid="bench-bar-legend"]')?.textContent?.includes("cxx:") || document.querySelector('[data-testid="bench-bar-legend"]')?.textContent?.includes("scene_read")`,
      4000,
      "benchmark C++ SceneReader category filter"
    );
    await cdp.eval(`document.querySelector('[data-testid="bench-filter-all"]').click()`);
    await cdp.waitFor(
      `document.querySelector('[data-testid="bench-bar-legend"]')?.textContent?.includes("get_iface")`,
      4000,
      "benchmark All filter restore"
    );
    await cdp.eval(`document.querySelector('[data-testid="bench-table-toggle"]').click()`);
    await cdp.waitFor(
      `!!document.querySelector('[data-testid="bench-latest-table"]') && !document.querySelector('[data-testid="bench-latest-chart"]')`,
      4000,
      "benchmark Table view toggle"
    );
    await cdp.eval(`document.querySelector('[data-testid="bench-table-toggle"]').click()`);
    await cdp.waitFor(
      `!!document.querySelector('[data-testid="bench-latest-chart"] svg')`,
      4000,
      "benchmark Chart view restore"
    );
    console.log("    ✓ Landing Live Progress teaser & nativeview-charts Benchmark Explorer (Log10/Linear, filters, Table view, landing-benchmarks.png) verified");

    // SPA navigation from Landing -> /progress (treemap weighting/area/drawer + 30-module search)
    await cdp.eval(`window.__SPA_ALIVE__ = "yes";`);
    await cdp.eval(`document.querySelector('[data-testid="docs-section-progress"]').click()`);
    await cdp.waitFor(`location.pathname.endsWith("/progress") && !!document.querySelector('[data-testid="progress-page"]')`, 5000, "SPA pushState to /progress");
    assert((await cdp.eval(`window.__SPA_ALIVE__`)) === "yes", "Progress nav reloaded the page!");
    await cdp.waitFor(
      `!!document.querySelector('[data-testid="progress-treemap-chart"] svg') && !!document.querySelector('[data-testid="progress-maturity-trend-chart"] svg')`,
      4000,
      "/progress nativeview-charts SVGs"
    );
    await cdp.eval(`document.querySelector('[data-testid="treemap-weight-equal"]').click()`);
    await cdp.waitFor(`document.querySelector('[data-testid="treemap-weight-equal"]')?.getAttribute("aria-pressed") === "true"`, 4000, "treemap Equal weight toggle");
    await cdp.eval(`document.querySelector('[data-testid="treemap-area-modules"]').click()`);
    assert(
      !(await cdp.eval(`!!document.querySelector('[data-testid="treemap-pkg-chips"]')`)),
      "treemap package chips must not exist"
    );
    await cdp.waitFor(
      `!!Array.from(document.querySelectorAll('[data-testid="progress-treemap-chart"] svg .nv-ch-tile[role="button"]')).find(t => t.getAttribute("aria-label")?.startsWith("camera —"))`,
      4000,
      "clickable camera tile in treemap SVG"
    );
    await cdp.eval(`(() => {
      const tile = Array.from(document.querySelectorAll('[data-testid="progress-treemap-chart"] svg .nv-ch-tile[role="button"]'))
        .find(t => t.getAttribute("aria-label")?.startsWith("camera —"));
      tile.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
    })()`);
    await cdp.waitFor(
      `document.querySelector('[data-testid="treemap-detail-drawer"]')?.textContent?.includes("modules/camera")`,
      4000,
      "treemap detail drawer after tile click"
    );
    assert(
      await cdp.eval(`(() => {
        const tile = Array.from(document.querySelectorAll('[data-testid="progress-treemap-chart"] svg .nv-ch-tile[role="button"]'))
          .find(t => t.getAttribute("aria-label")?.startsWith("camera —"));
        return tile?.getAttribute("data-selected") === "true" && tile?.getAttribute("aria-pressed") === "true";
      })()`),
      "clicked treemap tile must be marked selected and aria-pressed=true"
    );
    // Keyboard Enter activation on another tile updates drawer and preserves focus on the tile
    await cdp.eval(`(() => {
      const tile = Array.from(document.querySelectorAll('[data-testid="progress-treemap-chart"] svg .nv-ch-tile[role="button"]'))
        .find(t => t.getAttribute("aria-label")?.startsWith("charts —"));
      tile.focus();
      tile.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
    })()`);
    await cdp.waitFor(
      `document.querySelector('[data-testid="treemap-detail-drawer"]')?.textContent?.includes("modules/charts")`,
      4000,
      "treemap detail drawer after keyboard Enter on tile"
    );
    assert(
      await cdp.eval(`document.activeElement?.getAttribute("aria-label")?.startsWith("charts —")`),
      "keyboard activation on treemap tile must preserve focus on the tile"
    );
    // Shift+Space is ignored (must neither preventDefault nor change selection); plain Space activates without scrolling
    const shiftCheck = await cdp.eval(`(() => {
      const tile = Array.from(document.querySelectorAll('[data-testid="progress-treemap-chart"] svg .nv-ch-tile[role="button"]'))
        .find(t => t.getAttribute("aria-label")?.startsWith("camera —"));
      tile.focus();
      const shiftEv = new KeyboardEvent("keydown", { key: " ", shiftKey: true, bubbles: true, cancelable: true });
      tile.dispatchEvent(shiftEv);
      return {
        shiftIgnored: !shiftEv.defaultPrevented,
        stillCharts: !!document.querySelector('[data-testid="treemap-detail-drawer"]')?.textContent?.includes("modules/charts"),
      };
    })()`);
    assert(shiftCheck.shiftIgnored && shiftCheck.stillCharts, `Shift+Space handling mismatch: ${JSON.stringify(shiftCheck)}`);
    const spacePrevented = await cdp.eval(`(() => {
      const tile = Array.from(document.querySelectorAll('[data-testid="progress-treemap-chart"] svg .nv-ch-tile[role="button"]'))
        .find(t => t.getAttribute("aria-label")?.startsWith("camera —"));
      const spaceEv = new KeyboardEvent("keydown", { key: " ", bubbles: true, cancelable: true });
      tile.dispatchEvent(spaceEv);
      return spaceEv.defaultPrevented;
    })()`);
    assert(spacePrevented, "plain Space on treemap tile must preventDefault to avoid page scroll");
    await cdp.waitFor(
      `document.querySelector('[data-testid="treemap-detail-drawer"]')?.textContent?.includes("modules/camera")`,
      4000,
      "treemap detail drawer after Space key on tile"
    );
    await cdp.eval(`(() => {
      const inp = document.querySelector('[data-testid="module-matrix-search"]');
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
      setter.call(inp, "android");
      inp.dispatchEvent(new Event("input", { bubbles: true }));
    })()`);
    await cdp.waitFor(
      `!!document.querySelector('[data-testid="module-row-camera"]') && !document.querySelector('[data-testid="module-row-island"]')`,
      4000,
      "module matrix leaf search"
    );
    console.log("    ✓ SPA /progress dashboard (treemap weighting/filter/drawer + 30-module matrix search) verified");

    // SPA navigation from /progress -> /benchmarks (charts, WASM gauge, table search & Ops/s sort)
    await cdp.eval(`document.querySelector('[data-testid="docs-section-benchmarks"]').click()`);
    await cdp.waitFor(`location.pathname.endsWith("/benchmarks") && !!document.querySelector('[data-testid="benchmarks-page"]')`, 5000, "SPA pushState to /benchmarks");
    assert((await cdp.eval(`window.__SPA_ALIVE__`)) === "yes", "Benchmarks nav reloaded the page!");
    await cdp.waitFor(
      `!!document.querySelector('[data-testid="bench-latest-chart"] svg') && !!document.querySelector('[data-testid="bench-wasm-gauge"]')`,
      4000,
      "/benchmarks SVG chart and WASM gauge"
    );
    await cdp.eval(`document.querySelector('[data-testid="bench-sort-ops"] button').click()`);
    await cdp.waitFor(`document.querySelector('[data-testid="bench-sort-ops"]')?.getAttribute("aria-sort") === "descending"`, 4000, "benchmarks Ops/s descending sort");
    await cdp.eval(`document.querySelector('[data-testid="bench-sort-ops"] button').click()`);
    await cdp.waitFor(`document.querySelector('[data-testid="bench-sort-ops"]')?.getAttribute("aria-sort") === "ascending"`, 4000, "benchmarks Ops/s ascending sort");
    await cdp.eval(`(() => {
      const inp = document.querySelector('[data-testid="bench-table-search"]');
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
      setter.call(inp, "scene_read");
      inp.dispatchEvent(new Event("input", { bubbles: true }));
    })()`);
    await cdp.waitFor(
      `!!document.querySelector('[data-testid="bench-row-cxx::scene_read_all_1000"]') && !document.querySelector('[data-testid="bench-row-rust::abi/nv_get_interface/lookup_interface"]')`,
      4000,
      "benchmarks table search filter"
    );
    console.log("    ✓ SPA /benchmarks dashboard (nativeview-charts SVG, WASM gauge, Ops/s sort & search) verified");

    // SPA navigation from /benchmarks -> Examples Gallery (/examples)
    await cdp.eval(`document.querySelector('[data-testid="docs-section-examples"]').click()`);
    await cdp.waitFor(`location.pathname.endsWith("/examples")`, 5000, "SPA pushState to /examples");
    assert((await cdp.eval(`window.__SPA_ALIVE__`)) === "yes", "Examples nav reloaded the page!");
    await cdp.waitFor(`!!document.querySelector('[data-testid="examples-gallery-page"]')`, 4000, "examples gallery mount");
    await cdp.capturePng(path.join(shotsDir, "examples-gallery.png"));
    console.log("    ✓ SPA navigation to /examples verified (examples-gallery.png captured)");

    // Switch live embedded playground on /examples
    await cdp.eval(`document.querySelector('[data-testid="examples-pg-tab-crdt-simulator"]').click()`);
    await cdp.waitFor(`!!document.querySelector('[data-testid="pg-crdt-convergence"]')`, 4000, "gallery CRDT tab");

    // SPA navigation from Examples -> Docs (/docs) -> /docs/guides/ui-components
    await cdp.eval(`document.querySelector('[data-testid="docs-section-docs"]').click()`);
    await cdp.waitFor(`location.pathname.endsWith("/docs")`, 5000, "SPA pushState to /docs");
    assert((await cdp.eval(`window.__SPA_ALIVE__`)) === "yes", "Docs nav reloaded the page!");
    await cdp.eval(`document.querySelector('[data-testid="docs-nav-guides-ui-components"]').click()`);
    await cdp.waitFor(
      `location.pathname.endsWith("/docs/guides/ui-components") && !!document.querySelector('[data-testid="pg-ui-root"]')`,
      5000,
      "SPA sidebar nav to /docs/guides/ui-components"
    );
    await cdp.eval(`document.querySelector('[data-testid="pg-ui-btn-primary"]').click()`);
    await cdp.waitFor(
      `document.querySelector('[data-testid="pg-ui-count-badge"]')?.textContent?.includes("Actions: 1")`,
      4000,
      "UI playground button click"
    );
    await cdp.eval(`document.querySelector('[data-testid="pg-vlist-jump-75000"]').click()`);
    await cdp.waitFor(
      `document.querySelector('[data-testid="pg-vlist-selected"]')?.textContent?.includes("#75000")`,
      4000,
      "VirtualList jump to #75000"
    );
    console.log("    ✓ Docs /docs/guides/ui-components + UI Playground + 100k VirtualList verified");

    // ⌘K Search Modal + real binary SearchIndex query -> /docs/guides/local-first-crdt
    await cdp.eval(`window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", metaKey: true, bubbles: true, cancelable: true }))`);
    await cdp.waitFor(`!!document.querySelector('[data-testid="docs-search-dialog"]')`, 4000, "⌘K search modal open");
    await cdp.eval(`(() => {
      const inp = document.querySelector('[data-testid="docs-search-input"]');
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
      setter.call(inp, "CRDT");
      inp.dispatchEvent(new Event("input", { bubbles: true }));
    })()`);
    await cdp.waitFor(
      `document.querySelector('[data-testid="docs-search-hit-0"]')?.textContent?.toLowerCase()?.includes("crdt")`,
      4000,
      "SearchIndex filtering for CRDT"
    );
    await cdp.eval(`document.querySelector('[data-testid="docs-search-hit-0"]').click()`);
    await cdp.waitFor(
      `location.pathname.endsWith("/docs/guides/local-first-crdt") && !document.querySelector('[data-testid="docs-search-dialog"]')`,
      5000,
      "search hit navigation to /docs/guides/local-first-crdt"
    );
    assert((await cdp.eval(`window.__SPA_ALIVE__`)) === "yes", "Search navigation reloaded the page!");

    await cdp.eval(`document.querySelector('[data-testid="pg-crdt-a-edit"]').click()`);
    await cdp.eval(`document.querySelector('[data-testid="pg-crdt-b-edit"]').click()`);
    await cdp.eval(`document.querySelector('[data-testid="pg-crdt-sync"]').click()`);
    await cdp.waitFor(
      `document.querySelector('[data-testid="pg-crdt-convergence"]')?.textContent?.includes("Converged") && !document.querySelector('[data-testid="pg-crdt-bytes"]')?.textContent?.includes("0 B")`,
      4000,
      "CRDT simulator NvCrdtDelta sync"
    );
    console.log("    ✓ ⌘K SearchIndex + CRDT binary NvCrdtDelta convergence passed with 0 reloads");

    assert(cdp.consoleErrors.length === 0, `Desktop console errors: ${cdp.consoleErrors.join(" | ")}`);
    assert(cdp.pageErrors.length === 0, `Desktop page errors: ${cdp.pageErrors.join(" | ")}`);
    cdp.close();

    // -----------------------------------------------------------------------
    // 3. MOBILE RESPONSIVE CHECK (390x844) ON LANDING + WAVE C2B ZERO-CLS / REPLAY / SPA ON BENCHMARKS
    // -----------------------------------------------------------------------
    console.log("==> [3/5] Verifying mobile 390×844 Landing, zero-flicker /docs/reference/benchmarks, CLS===0, throttled-WASM replay & SPA nav...");
    const { cdp: mobCdp } = await createPageCdp(chrome.debugPort);
    await mobCdp.setViewport(390, 844, true, 2);
    await mobCdp.navigate(`${origin}/`);
    await mobCdp.waitFor(
      `window.__NV_DOCS__ && window.__NV_DOCS__.viewport_mode === "mobile"`,
      10000,
      "mobile landing hydration & responsive switch"
    );
    const mobInfo = await mobCdp.eval(`(() => {
      const toggle = document.querySelector('[data-testid="docs-mobile-menu-toggle"]');
      return {
        hasMenuToggle: !!toggle && getComputedStyle(toggle).display !== "none",
        hasLanding: !!document.querySelector('[data-testid="landing-page"]'),
        mismatches: window.__NV_DOCS__.mismatches,
        overflowX: document.documentElement.scrollWidth - window.innerWidth,
      };
    })()`);
    assert(mobInfo.hasMenuToggle, "Mobile missing visible hamburger Menu toggle");
    assert(mobInfo.hasLanding, "Mobile missing landing page");
    assert(mobInfo.mismatches === 0, `Mobile hydration mismatches: ${mobInfo.mismatches}`);
    assert(mobInfo.overflowX <= 2, `Mobile horizontal overflow: ${mobInfo.overflowX}px`);
    await mobCdp.capturePng(path.join(shotsDir, "landing-mobile.png"));

    await mobCdp.eval(`document.querySelector('[data-testid="docs-mobile-menu-toggle"]').click()`);
    await mobCdp.waitFor(`!!document.querySelector('[data-testid="docs-sidebar-drawer"]')`, 4000, "mobile drawer open");
    assert(mobCdp.consoleErrors.length === 0, `Mobile console errors: ${mobCdp.consoleErrors.join(" | ")}`);
    assert(mobCdp.pageErrors.length === 0, `Mobile page errors: ${mobCdp.pageErrors.join(" | ")}`);
    mobCdp.close();
    console.log("    ✓ Mobile 390×844 Landing + drawer verified (landing-mobile.png captured)");

    // 3b. Mobile (390×844) /docs/reference/benchmarks with JS DISABLED
    const { cdp: mobNoJs } = await createPageCdp(chrome.debugPort);
    await mobNoJs.setViewport(390, 844, true, 2);
    await mobNoJs.send("Emulation.setScriptExecutionDisabled", { value: true });
    await mobNoJs.navigate(`${origin}/docs/reference/benchmarks/`);
    const noJsBench = await mobNoJs.eval(`(() => {
      const sidebar = document.querySelector('[data-testid="docs-sidebar-desktop"]');
      const toc = document.querySelector('[data-testid="docs-toc"]');
      const toggle = document.querySelector('[data-testid="docs-mobile-menu-toggle"]');
      return {
        sidebarDisplay: sidebar ? getComputedStyle(sidebar).display : "missing",
        sidebarWidth: sidebar ? sidebar.getBoundingClientRect().width : -1,
        tocDisplay: toc ? getComputedStyle(toc).display : "missing",
        tocWidth: toc ? toc.getBoundingClientRect().width : -1,
        toggleDisplay: toggle ? getComputedStyle(toggle).display : "missing",
        toggleWidth: toggle ? toggle.getBoundingClientRect().width : -1,
        scrollWidth: document.documentElement.scrollWidth,
        hydrated: !!window.__NV_DOCS__,
      };
    })()`);
    assert(noJsBench.sidebarDisplay === "none" && noJsBench.sidebarWidth === 0, `Mobile JS-off sidebar must be hidden: ${JSON.stringify(noJsBench)}`);
    assert(noJsBench.tocDisplay === "none" && noJsBench.tocWidth === 0, `Mobile JS-off TOC must be hidden: ${JSON.stringify(noJsBench)}`);
    assert(noJsBench.toggleDisplay !== "none" && noJsBench.toggleWidth > 0, `Mobile JS-off menu toggle must be visible: ${JSON.stringify(noJsBench)}`);
    assert(noJsBench.scrollWidth <= 390, `Mobile JS-off scrollWidth ${noJsBench.scrollWidth} > 390`);
    assert(!noJsBench.hydrated, "Mobile JS-off must not hydrate");
    await mobNoJs.capturePng(path.join(shotsDir, "mobile-benchmarks-nojs.png"));
    mobNoJs.close();
    console.log(
      `    ✓ Mobile JS-off /docs/reference/benchmarks: sidebar=none(0px), toc=none(0px), menuToggle=${Math.round(noJsBench.toggleWidth)}px, scrollWidth=${noJsBench.scrollWidth}px`
    );

    // 3c. Mobile (390×844) /docs/reference/benchmarks live hydration + CLS === 0
    const { cdp: mobHyd } = await createPageCdp(chrome.debugPort);
    await mobHyd.setViewport(390, 844, true, 2);
    await mobHyd.send("Page.addScriptToEvaluateOnNewDocument", {
      source: `
        window.__NV_CLS__ = 0;
        window.__NV_HYDRATED_DETAIL__ = null;
        try {
          new PerformanceObserver((list) => {
            for (const entry of list.getEntries()) {
              if (!entry.hadRecentInput) window.__NV_CLS__ += entry.value;
            }
          }).observe({ type: "layout-shift", buffered: true });
        } catch (_) {}
        window.addEventListener("nv:docs-hydrated", (ev) => {
          window.__NV_HYDRATED_DETAIL__ = ev.detail;
        });
      `,
    });
    await mobHyd.navigate(`${origin}/docs/reference/benchmarks/`);
    await mobHyd.waitFor(`!!window.__NV_HYDRATED_DETAIL__ || !!window.__NV_DOCS_ERROR__`, 12000, "mobile benchmarks hydration");
    await mobHyd.eval(`new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))`);
    const mobHydInfo = await mobHyd.eval(`(() => {
      if (window.__NV_DOCS_ERROR__) return { error: window.__NV_DOCS_ERROR__ };
      const c = window.__NV_DOCS__;
      return {
        cls: window.__NV_CLS__,
        detail: window.__NV_HYDRATED_DETAIL__,
        adopted: c.adopted_nodes,
        mismatches: c.mismatches,
        replaced: c.replaced_nodes,
        replayed: c.replayed_events,
        reconciled: c.reconciled_dirty_controls,
        scrollWidth: document.documentElement.scrollWidth,
      };
    })()`);
    assert(!mobHydInfo.error, `Mobile benchmarks hydration error: ${mobHydInfo.error}`);
    assert(mobHydInfo.cls < 0.001, `Mobile benchmarks CLS too high: ${mobHydInfo.cls}`);
    assert(mobHydInfo.mismatches === 0, `Mobile benchmarks mismatches=${mobHydInfo.mismatches}`);
    assert(mobHydInfo.replaced === 0, `Mobile benchmarks replaced=${mobHydInfo.replaced}`);
    assert(mobHydInfo.adopted > 50, `Mobile benchmarks adopted=${mobHydInfo.adopted}`);
    assert(mobHydInfo.scrollWidth <= 390, `Mobile hydrated scrollWidth=${mobHydInfo.scrollWidth}`);
    assert(
      typeof mobHydInfo.detail?.replayed_events === "number" &&
      typeof mobHydInfo.detail?.reconciled_dirty_controls === "number",
      `nv:docs-hydrated missing replay telemetry: ${JSON.stringify(mobHydInfo.detail)}`
    );
    await mobHyd.capturePng(path.join(shotsDir, "mobile-benchmarks-hydrated.png"));
    assert(mobHyd.consoleErrors.length === 0, `Mobile benchmarks console errors: ${mobHyd.consoleErrors.join(" | ")}`);
    assert(mobHyd.pageErrors.length === 0, `Mobile benchmarks page errors: ${mobHyd.pageErrors.join(" | ")}`);
    mobHyd.close();
    console.log(
      `    ✓ Mobile hydrated /docs/reference/benchmarks: CLS=${mobHydInfo.cls.toFixed(6)}, adopted=${mobHydInfo.adopted}, mismatches=0, scrollWidth=${mobHydInfo.scrollWidth}px`
    );

    // 3d. Throttled-WASM Pre-Hydration Event Replay (Menu click + Cmd+K shortcut)
    async function runThrottledReplayScenario(actionExpr, assertReadyExpr, shotName, label) {
      const { cdp: rCdp } = await createPageCdp(chrome.debugPort);
      await rCdp.setViewport(390, 844, true, 2);
      const heldRequests = [];
      let releaseResolver = null;
      const wasmHeld = new Promise((resolve) => { releaseResolver = resolve; });
      rCdp.ws.addEventListener("message", (ev) => {
        const msg = JSON.parse(typeof ev.data === "string" ? ev.data : ev.data.toString());
        if (msg.method === "Fetch.requestPaused") {
          heldRequests.push(msg.params.requestId);
          if (releaseResolver) {
            releaseResolver();
            releaseResolver = null;
          }
        }
      });
      await rCdp.send("Fetch.enable", {
        patterns: [{ urlPattern: "*nativeview_docs_site.js*", requestStage: "Request" }],
      });
      await rCdp.send("Page.addScriptToEvaluateOnNewDocument", {
        source: `
          window.__NV_HYDRATED_DETAIL__ = null;
          window.addEventListener("nv:docs-hydrated", (ev) => {
            window.__NV_HYDRATED_DETAIL__ = ev.detail;
          });
        `,
      });
      await rCdp.send("Page.navigate", { url: `${origin}/docs/reference/benchmarks/` });
      await Promise.race([
        wasmHeld,
        new Promise((_, rej) => setTimeout(() => rej(new Error(`Timed out intercepting nativeview_docs_site.js for ${label}`)), 8000)),
      ]);
      await rCdp.waitFor(
        `typeof document.__nvHost?.replay?.app === "function" && !!document.querySelector('[data-testid="docs-mobile-menu-toggle"]')`,
        8000,
        `${label} SSR DOM & replay script ready`
      );
      const preHydrated = await rCdp.eval(`!!window.__NV_DOCS__`);
      assert(!preHydrated, `${label}: WASM must still be gated before pre-hydration interaction`);
      await rCdp.eval(actionExpr);
      for (const requestId of heldRequests) {
        await rCdp.send("Fetch.continueRequest", { requestId });
      }
      await rCdp.send("Fetch.disable");
      await rCdp.waitFor(`!!window.__NV_HYDRATED_DETAIL__`, 12000, `${label} hydration after WASM release`);
      await rCdp.waitFor(assertReadyExpr, 5000, `${label} replayed UI effect`);
      const replayInfo = await rCdp.eval(`({
        replayed: window.__NV_DOCS__.replayed_events,
        detailReplayed: window.__NV_HYDRATED_DETAIL__?.replayed_events,
        mismatches: window.__NV_DOCS__.mismatches,
      })`);
      assert(replayInfo.replayed >= 1, `${label}: expected replayed_events >= 1, got ${replayInfo.replayed}`);
      assert(replayInfo.detailReplayed === replayInfo.replayed, `${label}: CustomEvent replayed_events mismatch`);
      assert(replayInfo.mismatches === 0, `${label}: mismatches=${replayInfo.mismatches}`);
      if (shotName) {
        await rCdp.capturePng(path.join(shotsDir, shotName));
      }
      assert(rCdp.consoleErrors.length === 0, `${label} console errors: ${rCdp.consoleErrors.join(" | ")}`);
      assert(rCdp.pageErrors.length === 0, `${label} page errors: ${rCdp.pageErrors.join(" | ")}`);
      rCdp.close();
      return replayInfo;
    }

    const menuReplay = await runThrottledReplayScenario(
      `document.querySelector('[data-testid="docs-mobile-menu-toggle"]').click()`,
      `!!document.querySelector('[data-testid="docs-sidebar-drawer"]')`,
      "mobile-drawer-replayed.png",
      "throttled-WASM mobile Menu tap replay"
    );
    console.log(`    ✓ Pre-hydration Menu tap replayed upon WASM load (replayed_events=${menuReplay.replayed}, mobile-drawer-replayed.png captured)`);

    const cmdKReplay = await runThrottledReplayScenario(
      `window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", metaKey: true, bubbles: true, cancelable: true }))`,
      `!!document.querySelector('[data-testid="docs-search-dialog"]')`,
      null,
      "throttled-WASM Meta+K replay"
    );
    console.log(`    ✓ Pre-hydration Meta+K replayed upon WASM load (replayed_events=${cmdKReplay.replayed})`);

    // 3e. Desktop (1440×900) /docs/reference/benchmarks screenshot + Post-hydration <a href> SPA Navigation
    const { cdp: deskBench } = await createPageCdp(chrome.debugPort);
    await deskBench.setViewport(1440, 900, false, 1);
    await deskBench.navigate(`${origin}/docs/reference/benchmarks/`);
    await deskBench.waitFor(`!!window.__NV_DOCS__`, 12000, "desktop benchmarks hydration");
    await deskBench.capturePng(path.join(shotsDir, "desktop-benchmarks.png"));
    await deskBench.eval(`window.__nvSpaMarker = 42;`);
    const beforePath = await deskBench.eval(`location.pathname`);
    await deskBench.eval(`document.querySelector('[data-testid="docs-nav-getting-started-quickstart"]').click()`);
    await deskBench.waitFor(
      `location.pathname !== ${JSON.stringify(beforePath)} && location.pathname.includes("/getting-started/quickstart")`,
      5000,
      "post-hydration <a href> SPA navigation"
    );
    const spaMarkerAfter = await deskBench.eval(`window.__nvSpaMarker`);
    assert(spaMarkerAfter === 42, `Post-hydration SPA click caused full page reload! marker=${spaMarkerAfter}`);
    assert(deskBench.consoleErrors.length === 0, `Desktop benchmarks console errors: ${deskBench.consoleErrors.join(" | ")}`);
    assert(deskBench.pageErrors.length === 0, `Desktop benchmarks page errors: ${deskBench.pageErrors.join(" | ")}`);
    deskBench.close();
    console.log("    ✓ Desktop /docs/reference/benchmarks captured + post-hydration <a href> SPA nav preserved window.__nvSpaMarker === 42");

    // 3f. Deep Table & Inline Flow Layout Audit on why-nativeview, quickstart & benchmarks (1440, 1100, 390)
    const { cdp: layoutCdp } = await createPageCdp(chrome.debugPort);
    const layoutExpr = `(() => {
      const docOverflow = document.documentElement.scrollWidth - window.innerWidth;
      // Only the content panes scroll: the document itself must never exceed the viewport.
      const docOverflowY = document.documentElement.scrollHeight - window.innerHeight;
      const main = document.querySelector('[data-testid="docs-main-scroll"]');
      const mainOverflow = main ? main.scrollWidth - main.clientWidth : 0;
      const cellOverlaps = [];
      const textOverflows = [];
      for (const tbl of document.querySelectorAll('table, [role="table"]')) {
        const rows = tbl.querySelectorAll('tr, [role="row"]');
        rows.forEach((row, ri) => {
          const cells = Array.from(row.children).filter(
            (c) => ["TH", "TD"].includes(c.tagName) || ["columnheader", "cell"].includes(c.getAttribute("role"))
          );
          for (let i = 0; i < cells.length; i++) {
            const c = cells[i];
            const cr = c.getBoundingClientRect();
            if (i + 1 < cells.length) {
              const nr = cells[i + 1].getBoundingClientRect();
              if (cr.right > nr.left + 1) {
                cellOverlaps.push({ row: ri, col: i, right: Math.round(cr.right), nextLeft: Math.round(nr.left) });
              }
            }
            for (const child of c.querySelectorAll("span, code, a, strong, em, s")) {
              for (const r of child.getClientRects()) {
                if (r.width > 0 && r.right > cr.right + 2) {
                  textOverflows.push({
                    row: ri,
                    col: i,
                    text: (child.textContent || "").slice(0, 32),
                    childRight: Math.round(r.right),
                    cellRight: Math.round(cr.right),
                  });
                }
              }
            }
          }
        });
      }
      const danglingPunct = [];
      for (const code of document.querySelectorAll('[data-testid="docs-inline-code"]')) {
        const cRects = code.getClientRects();
        if (!cRects.length) continue;
        const cFirst = cRects[0];
        const cLast = cRects[cRects.length - 1];
        const prev = code.previousElementSibling;
        if (prev && /[(\\[]$/.test(prev.textContent || "")) {
          const pRects = prev.getClientRects();
          const pLast = pRects[pRects.length - 1];
          if (pLast && Math.abs(cFirst.top - pLast.top) > 12) {
            danglingPunct.push({ kind: "open", prev: (prev.textContent || "").slice(-12), code: code.textContent, dy: Math.round(cFirst.top - pLast.top) });
          }
        }
        const next = code.nextElementSibling;
        if (next && /^[)\\],.;:!?]/.test(next.textContent || "")) {
          const nRects = next.getClientRects();
          const nFirst = nRects[0];
          if (nFirst && Math.abs(nFirst.top - cLast.top) > 12) {
            danglingPunct.push({ kind: "close", code: code.textContent, next: (next.textContent || "").slice(0, 12), dy: Math.round(nFirst.top - cLast.top) });
          }
        }
      }
      return {
        docOverflow,
        docOverflowY,
        mainOverflow,
        cellOverlaps,
        textOverflows: textOverflows.slice(0, 8),
        danglingPunct: danglingPunct.slice(0, 8),
        mismatches: window.__NV_DOCS__?.mismatches ?? -1,
      };
    })()`;

    for (const [vw, vh, mob] of [[1440, 900, false], [1100, 900, false], [390, 844, true]]) {
      await layoutCdp.setViewport(vw, vh, mob, mob ? 2 : 1);
      for (const route of ["/docs/getting-started/why-nativeview/", "/docs/getting-started/quickstart/", "/docs/reference/benchmarks/"]) {
        await layoutCdp.navigate(`${origin}${route}`);
        await layoutCdp.waitFor(`!!window.__NV_DOCS__ || !!window.__NV_DOCS_ERROR__`, 12000, `${vw}x${vh} ${route} hydration`);
        const res = await layoutCdp.eval(layoutExpr);
        assert(res.mismatches === 0, `${vw}x${vh} ${route}: hydration mismatches=${res.mismatches}`);
        assert(res.docOverflow <= 1, `${vw}x${vh} ${route}: document horizontal overflow ${res.docOverflow}px`);
        assert(res.docOverflowY <= 1, `${vw}x${vh} ${route}: document vertical overflow ${res.docOverflowY}px (page scrolls besides the content pane)`);
        assert(res.mainOverflow <= 1, `${vw}x${vh} ${route}: main scroll horizontal overflow ${res.mainOverflow}px`);
        assert(res.cellOverlaps.length === 0, `${vw}x${vh} ${route}: overlapping table cells: ${JSON.stringify(res.cellOverlaps)}`);
        assert(res.textOverflows.length === 0, `${vw}x${vh} ${route}: table cell text overflows: ${JSON.stringify(res.textOverflows)}`);
        assert(res.danglingPunct.length === 0, `${vw}x${vh} ${route}: dangling punctuation around inline code: ${JSON.stringify(res.danglingPunct)}`);
      }
    }
    assert(layoutCdp.consoleErrors.length === 0, `Layout audit console errors: ${layoutCdp.consoleErrors.join(" | ")}`);
    assert(layoutCdp.pageErrors.length === 0, `Layout audit page errors: ${layoutCdp.pageErrors.join(" | ")}`);
    layoutCdp.close();
    console.log("    ✓ Table overlap, overflow & inline-code cohesion audit passed across 1440/1100/390px");

    // -----------------------------------------------------------------------
    // 4. LIVE LAZY-LOADED WASM EXAMPLE APPS (/examples/studio/ & /examples/kitchen-sink/)
    // -----------------------------------------------------------------------
    await runPass2Scenarios({ createPageCdp, debugPort: chrome.debugPort, origin, shotsDir, path, assert });
    await runThemeScenarios({ createPageCdp, debugPort: chrome.debugPort, origin, shotsDir, path, assert });
    await runIslandScenarios({ createPageCdp, debugPort: chrome.debugPort, origin, assert });
    await runNativeControlsScenarios({ createPageCdp, debugPort: chrome.debugPort, origin, shotsDir, path, assert });

    console.log("==> [4/5] Verifying coordinated NV Islands (/examples/studio/ & /examples/kitchen-sink/)...");

    // 4a. Staging hygiene: zero legacy `_runtime/`, content-hashed `_islands/<slug>/<hash>/`
    assert(
      !fs.existsSync(path.join(distDir, "examples", "_runtime")),
      `Legacy ${distDir}/examples/_runtime/ must not exist`
    );
    const hasStagedStudio = fs.existsSync(path.join(distDir, "examples", "_islands", "studio"));
    const hasStagedKs = fs.existsSync(path.join(distDir, "examples", "_islands", "kitchen-sink"));
    const examplesLive = hasStagedStudio && hasStagedKs;
    if (!allowExampleFallback) {
      assert(
        hasStagedStudio && hasStagedKs,
        `Missing staged island bundles in ${distDir}/examples/_islands/{studio,kitchen-sink}; build with --with-examples or pass --allow-example-fallback`
      );
      for (const slug of ["studio", "kitchen-sink"]) {
        const slugDir = path.join(distDir, "examples", "_islands", slug);
        const entries = fs.readdirSync(slugDir, { withFileTypes: true }).filter((d) => d.isDirectory());
        assert(
          entries.length === 1 && /^[0-9a-f]{16}$/.test(entries[0].name),
          `Expected exactly one 16-hex content-hashed dir under examples/_islands/${slug}, got: ${entries.map((e) => e.name).join(", ")}`
        );
      }
    }

    // 4b. JS-disabled Cold Frame-0 SSR check for /examples/studio/ & /examples/kitchen-sink/
    for (const [slug, needle] of [
      ["studio", "AETHER"],
      ["kitchen-sink", "NV Kitchen Sink"],
    ]) {
      const resp = await fetch(`${origin}/examples/${slug}/`);
      assert(resp.status === 200, `Expected HTTP 200 for /examples/${slug}/, got ${resp.status}`);
      const html = await resp.text();
      assert(html.includes(`data-nv-island="island-${slug}" data-nv-hydrate="load"`), `/examples/${slug}/ missing data-nv-island`);
      assert(html.includes(`data-nv-scope="island-${slug}"`), `/examples/${slug}/ missing data-nv-scope`);
      assert(html.includes(needle), `/examples/${slug}/ cold SSR missing Frame-0 content "${needle}"`);
      assert(html.includes("data-nv-ssr"), `/examples/${slug}/ cold SSR missing <style data-nv-ssr>`);
    }
    console.log("    ✓ Cold Frame-0 SSR + content-hashed staging (zero _runtime/) verified for studio & kitchen-sink");

    const { cdp: exCdp } = await createPageCdp(chrome.debugPort);
    await exCdp.setViewport(1440, 900, false, 1);

    await exCdp.navigate(`${origin}/examples/studio/`);
    await exCdp.waitFor(
      `!!document.querySelector('[data-testid="example-island-page"]') && !!document.getElementById("island-studio")`,
      10000,
      "Studio island host render"
    );
    const studioMeta = await exCdp.eval(`({
      backTag: document.querySelector('[data-testid="portal-back-examples"]')?.tagName || "",
      backHref: document.querySelector('[data-testid="portal-back-examples"]')?.getAttribute("href") || "",
      switchStudioTag: document.querySelector('[data-testid="portal-switch-studio"]')?.tagName || "",
      switchKsTag: document.querySelector('[data-testid="portal-switch-kitchen-sink"]')?.tagName || "",
      suspendTag: document.querySelector('[data-testid="portal-suspend-btn"]')?.tagName || "",
      resetTag: document.querySelector('[data-testid="portal-reset-btn"]')?.tagName || "",
      iframeCount: document.querySelectorAll("iframe").length,
    })`);
    assert(studioMeta.iframeCount === 0, "Expected zero <iframe> elements on /examples/studio/");
    assert(
      studioMeta.backTag === "A" && studioMeta.backHref.includes("/examples") &&
      studioMeta.switchStudioTag === "A" && studioMeta.switchKsTag === "A" &&
      studioMeta.suspendTag === "BUTTON" && studioMeta.resetTag === "BUTTON",
      `Island toolbar controls must be semantic <a>/<button> elements: ${JSON.stringify(studioMeta)}`
    );

    if (allowExampleFallback && !hasStagedStudio) {
      console.log("    ! /examples/studio/ skipped live WASM checks (--allow-example-fallback with no staged bundles)");
    } else {
      // Wait for Studio island to reach either mounted or failed — failed is ALWAYS fatal.
      const studioFinal = await exCdp.waitFor(
        `(() => {
          const root = document.getElementById("island-studio");
          const st = root?.dataset?.nvIslandState || "";
          if (st === "failed") return "failed";
          if (st === "mounted" && (root.innerText || "").includes("AETHER")) return "mounted";
          return false;
        })()`,
        15000,
        "Studio Island mount"
      );
      assert(studioFinal === "mounted", `/examples/studio/ island failed to mount (state=${studioFinal})`);
      const hostCount = await exCdp.eval(`document.__nvHost?.surfaces?.length || 0`);
      assert(hostCount >= 2, `Expected >= 2 coordinated surfaces in document.__nvHost, got ${hostCount}`);
      await new Promise((r) => setTimeout(r, 250));
      await exCdp.capturePng(path.join(shotsDir, "example-studio-live.png"));
      console.log(`    ✓ /examples/studio/ coordinated Island mounted (surfaces=${hostCount}, zero iframes, example-studio-live.png captured)`);

      // 4c. Child-first key arbitration on Studio: real PRIMARY+K inside Studio opens Studio's
      //     command palette, NEVER the host docs' search dialog; real Escape closes Studio's palette.
      const primaryMod = process.platform === "darwin" ? 4 : 2;
      await exCdp.eval(`(() => {
        const root = document.getElementById("island-studio");
        const target = root.querySelector('[data-testid="btn-command-palette"]') || root.querySelector('button, [tabindex]') || root;
        if (typeof target.focus === "function") target.focus();
      })()`);
      await realKey(exCdp, { key: "k", code: "KeyK", keyCode: 75, modifiers: primaryMod });
      await exCdp.waitFor(
        `document.querySelector('#island-studio [data-testid="command-palette"]')?.matches(":modal") === true`,
        4000,
        "Studio child-first Cmd+K opens Studio command palette"
      );
      const hostSearchWhileStudio = await exCdp.eval(
        `document.querySelector('[data-testid="docs-search-dialog"]')?.matches(":modal") === true`
      );
      assert(!hostSearchWhileStudio, "Child-first key arbitration failed: Studio Cmd+K leaked to host docs-search-dialog!");
      await realKey(exCdp, { key: "Escape", code: "Escape", keyCode: 27 });
      await exCdp.waitFor(
        `(() => {
          const dlg = document.querySelector('#island-studio [data-testid="command-palette"]');
          return !dlg || !dlg.matches(":modal");
        })()`,
        4000,
        "Escape closes Studio command palette"
      );
      console.log("    ✓ Child-first key arbitration verified: Studio consumed Cmd+K without opening host search");

      // 4d. Suspend Studio -> SPA switch to Kitchen Sink -> verify zero leaked suspend state & zero reload
      await exCdp.eval(`window.__SPA_ALIVE__ = "yes";`);
      await exCdp.eval(`document.querySelector('[data-testid="portal-suspend-btn"]').click()`);
      await exCdp.waitFor(
        `document.getElementById("island-studio")?.dataset?.nvIslandState === "paused"`,
        5000,
        "Studio Island paused before SPA switch"
      );
      await exCdp.eval(`document.querySelector('[data-testid="portal-switch-kitchen-sink"]').click()`);
      const ksFinal = await exCdp.waitFor(
        `(() => {
          const root = document.getElementById("island-kitchen-sink");
          const st = root?.dataset?.nvIslandState || "";
          if (st === "failed") return "failed";
          const txt = root?.innerText || "";
          if (st === "mounted" && txt.includes("NV Kitchen Sink") && txt.includes("Count: 0")) return "mounted";
          return false;
        })()`,
        15000,
        "Kitchen Sink Island SPA switch + Count: 0 render"
      );
      assert(ksFinal === "mounted", `/examples/kitchen-sink/ island failed to mount after SPA switch (state=${ksFinal})`);
      const spaSwitchState = await exCdp.eval(`({
        alive: window.__SPA_ALIVE__,
        staleStudio: !!document.getElementById("island-studio"),
        suspendLabel: (document.querySelector('[data-testid="portal-suspend-btn"]')?.textContent || "").trim(),
      })`);
      assert(spaSwitchState.alive === "yes", "SPA switch /examples/studio -> /examples/kitchen-sink reloaded the page!");
      assert(!spaSwitchState.staleStudio, "Stale #island-studio DOM remained after SPA switch!");
      assert(spaSwitchState.suspendLabel === "Suspend", `Suspend state leaked across SPA switch (button="${spaSwitchState.suspendLabel}")`);
      console.log("    ✓ SPA switch studio(paused) -> kitchen-sink preserved SPA & isolated suspend state");

      // 4e. Unconsumed key inside Kitchen Sink (alt_mod+K, not bound by Kitchen Sink's FocusAndShortcutsCard)
      //     bubbles up to the enclosing host docs surface to open docs-search-dialog.
      const altMod = process.platform === "darwin" ? 2 : 4;
      await exCdp.eval(`(() => {
        const root = document.getElementById("island-kitchen-sink");
        const target = root.querySelector('[data-testid="ks-counter-inc"]') || root.querySelector('button, [tabindex]') || root;
        if (typeof target.focus === "function") target.focus();
      })()`);
      await realKey(exCdp, { key: "k", code: "KeyK", keyCode: 75, modifiers: altMod });
      await exCdp.waitFor(
        `document.querySelector('[data-testid="docs-search-dialog"]')?.matches(":modal") === true`,
        4000,
        "Unconsumed Kitchen Sink alt+K bubbles to host docs-search-dialog"
      );
      await realKey(exCdp, { key: "Escape", code: "Escape", keyCode: 27 });
      await exCdp.waitFor(
        `(() => {
          const dlg = document.querySelector('[data-testid="docs-search-dialog"]');
          return !dlg || !dlg.matches(":modal");
        })()`,
        4000,
        "Escape closes host docs-search-dialog"
      );
      console.log("    ✓ Unconsumed key inside Kitchen Sink bubbled up to host search dialog");

      // 4f. Live theme propagation (CHANNEL_ID_THEME) from docs host -> Kitchen Sink island
      const ksBgDark = await exCdp.eval(`(() => {
        const el = document.querySelector('#island-kitchen-sink [data-testid="kitchen-sink-root"]');
        return el ? getComputedStyle(el).backgroundColor : "";
      })()`);
      assert(
        ksBgDark && ksBgDark !== "rgba(0, 0, 0, 0)" && ksBgDark !== "transparent",
        `Expected painted dark background on kitchen-sink-root, got ${JSON.stringify(ksBgDark)}`
      );
      await exCdp.eval(`document.querySelector('[data-testid="docs-theme-mode-light"]').click()`);
      await exCdp.waitFor(
        `(() => {
          const el = document.querySelector('#island-kitchen-sink [data-testid="kitchen-sink-root"]');
          const bg = el ? getComputedStyle(el).backgroundColor : "";
          return bg !== "" && bg !== "rgba(0, 0, 0, 0)" && bg !== ${JSON.stringify(ksBgDark)};
        })()`,
        5000,
        "Kitchen Sink island live light theme via CHANNEL_ID_THEME"
      );
      await exCdp.eval(`document.querySelector('[data-testid="docs-theme-mode-system"]').click()`);
      await exCdp.waitFor(
        `(() => {
          const el = document.querySelector('#island-kitchen-sink [data-testid="kitchen-sink-root"]');
          return (el ? getComputedStyle(el).backgroundColor : "") === ${JSON.stringify(ksBgDark)};
        })()`,
        5000,
        "Kitchen Sink island dark theme restore via CHANNEL_ID_THEME"
      );
      console.log(`    ✓ Live theme propagation over CHANNEL_ID_THEME verified (dark=${ksBgDark})`);

      // 4g. Suspend ignores clicks, Resume preserves state, Persistence survives reload, Reset clears storage across reload
      const clickKsInc = `(() => {
        const root = document.getElementById("island-kitchen-sink");
        const btn = root.querySelector('[data-testid="ks-counter-inc"]')
          || Array.from(root.querySelectorAll("[data-nv-id]")).find((el) => el.textContent && el.textContent.trim() === "Increment +");
        if (!btn) throw new Error("Kitchen Sink Increment + button not found");
        btn.click();
      })()`;
      await exCdp.eval(clickKsInc);
      await exCdp.waitFor(
        `(document.getElementById("island-kitchen-sink")?.innerText || "").includes("Count: 1")`,
        5000,
        "Kitchen Sink Island increment Count: 0 -> 1"
      );

      // Pause -> click ignored while suspended -> Resume preserves Count: 1
      await exCdp.eval(`document.querySelector('[data-testid="portal-suspend-btn"]').click()`);
      await exCdp.waitFor(
        `document.getElementById("island-kitchen-sink")?.dataset?.nvIslandState === "paused"`,
        5000,
        "Kitchen Sink Island paused"
      );
      await exCdp.eval(clickKsInc);
      await new Promise((r) => setTimeout(r, 200));
      const countWhilePaused = await exCdp.eval(`(document.getElementById("island-kitchen-sink")?.innerText || "").includes("Count: 1")`);
      assert(countWhilePaused, "Suspended island processed a click while paused!");

      await exCdp.eval(`document.querySelector('[data-testid="portal-suspend-btn"]').click()`);
      await exCdp.waitFor(
        `document.getElementById("island-kitchen-sink")?.dataset?.nvIslandState === "resumed" && (document.getElementById("island-kitchen-sink")?.innerText || "").includes("Count: 1")`,
        5000,
        "Kitchen Sink Island resumed with Count: 1 intact"
      );

      // Increment after resume -> wait for debounced snapshot save -> reload -> Count: 2 restored!
      await exCdp.eval(clickKsInc);
      await exCdp.waitFor(
        `(document.getElementById("island-kitchen-sink")?.innerText || "").includes("Count: 2")`,
        5000,
        "Kitchen Sink Island increment after resume Count: 1 -> 2"
      );
      await new Promise((r) => setTimeout(r, 600));
      await exCdp.navigate(`${origin}/examples/kitchen-sink/`);
      const ksAfterReload = await exCdp.waitFor(
        `(() => {
          const root = document.getElementById("island-kitchen-sink");
          const st = root?.dataset?.nvIslandState || "";
          if (st === "failed") return "failed";
          if (st === "mounted" && (root.innerText || "").includes("Count: 2")) return "mounted";
          return false;
        })()`,
        15000,
        "Kitchen Sink Island restored Count: 2 after reload"
      );
      assert(ksAfterReload === "mounted", `Kitchen Sink Island did not restore Count: 2 after reload (${ksAfterReload})`);

      // Reset clears in-place AND persists cleared state across reload (Count: 0)!
      await exCdp.eval(`document.querySelector('[data-testid="portal-reset-btn"]').click()`);
      await exCdp.waitFor(
        `(document.getElementById("island-kitchen-sink")?.innerText || "").includes("Count: 0")`,
        5000,
        "Kitchen Sink Island reset Count: 2 -> 0"
      );
      await new Promise((r) => setTimeout(r, 300));
      await exCdp.navigate(`${origin}/examples/kitchen-sink/`);
      const ksAfterResetReload = await exCdp.waitFor(
        `(() => {
          const root = document.getElementById("island-kitchen-sink");
          const st = root?.dataset?.nvIslandState || "";
          if (st === "failed") return "failed";
          if (st === "mounted" && (root.innerText || "").includes("Count: 0")) return "mounted";
          return false;
        })()`,
        15000,
        "Kitchen Sink Island stays Count: 0 after reset + reload"
      );
      assert(ksAfterResetReload === "mounted", `Kitchen Sink Island did not stay Count: 0 after reset + reload (${ksAfterResetReload})`);
      console.log("    ✓ Suspend/ignore-click/Resume, persistence across reload (Count: 2), and Reset persistence across reload (Count: 0) verified");

      const collapsedExpr = `${COLLAPSED_JS}(document)`;
      for (const slug of ["studio", "kitchen-sink"]) {
        for (const [vw, vh, mob] of [[1440, 900, false], [390, 844, true]]) {
          await exCdp.setViewport(vw, vh, mob, mob ? 2 : 1);
          await exCdp.navigate(`${origin}/examples/${slug}/`);
          await exCdp.waitFor(
            `(() => {
              const root = document.getElementById("island-${slug}");
              if (root?.dataset?.nvIslandState === "failed") throw new Error("${slug} island failed");
              return root?.dataset?.nvIslandState === "mounted" && (root.querySelectorAll(".nv").length || 0) > 20;
            })()`,
            15000,
            `${slug} ${vw}px live island render`
          );
          await new Promise((r) => setTimeout(r, 300));
          const collapsed = await exCdp.eval(collapsedExpr);
          assert(collapsed.length === 0, `/examples/${slug}/ ${vw}px: flex items collapsed below their content: ${collapsed.join(" | ")}`);
        }
      }
      console.log("    ✓ /examples/{studio,kitchen-sink}/ keep every flex item at its content height (1440 + 390px)");
    }

    const exErrors = examplesLive
      ? exCdp.consoleErrors
      : exCdp.consoleErrors.filter((e) => !e.includes("island-studio failed to load") && !e.includes("island-kitchen-sink failed to load"));
    assert(exErrors.length === 0, `Examples console errors: ${exErrors.join(" | ")}`);
    assert(exCdp.pageErrors.length === 0, `Examples page errors: ${exCdp.pageErrors.join(" | ")}`);
    exCdp.close();

    console.log(
      examplesLive
        ? "==> [5/5] ALL HEADLESS CHROME LANDING + DOCS + LIVE WASM EXAMPLES E2E CHECKS PASSED!"
        : "==> [5/5] HEADLESS CHROME LANDING + DOCS E2E CHECKS PASSED (live WASM examples NOT verified: fallback allowed)"
    );
  } finally {
    try { chrome.proc.kill("SIGTERM"); } catch {}
    try { fs.rmSync(chrome.userDataDir, { recursive: true, force: true }); } catch {}
    server.close();
  }
}

run().catch((err) => {
  console.error(err?.stack || String(err));
  process.exit(1);
});
