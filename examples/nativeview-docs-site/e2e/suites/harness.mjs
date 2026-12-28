import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import {
  CdpClient,
  capturePng,
  collectPageErrors,
  createPageTarget,
  evalJs,
  findChromeBinary,
  launchHeadlessChrome as launchSharedChrome,
  navigateAndWait,
  pollUntil,
  setViewport,
  stopChrome,
} from "../../../../scripts/e2e/chrome_cdp.mjs";

export { findChromeBinary, stopChrome };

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
  return launchSharedChrome(chromeBin, {
    profilePrefix: "nv-docs-e2e-chrome-",
    windowSize: "1440,900",
    sandbox: false,
    disableGpu: true,
    extraArgs,
  });
}

export class CdpSession extends CdpClient {
  constructor(wsUrl) {
    super(wsUrl);
    this.consoleErrors = [];
    this.pageErrors = [];
  }

  async connect() {
    await super.connect();
    collectPageErrors(this, {
      consoleErrors: this.consoleErrors,
      pageErrors: this.pageErrors,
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

  eval(expression) {
    return evalJs(this, expression);
  }

  setViewport(width, height, mobile = false, scale = 1) {
    return setViewport(this, width, height, mobile, scale);
  }

  navigate(url) {
    return navigateAndWait(this, url, 15_000);
  }

  waitFor(fnExpr, timeoutMs = 10_000, label = "condition") {
    return pollUntil(label, () => this.eval(fnExpr), {
      timeoutMs,
      intervalMs: 50,
      swallowErrors: false,
    });
  }

  async capturePng(outPath) {
    await capturePng(this, outPath);
  }
}

export function assert(cond, msg) {
  if (!cond) throw new Error(`ASSERTION FAILED: ${msg}`);
}

export async function createPageCdp(debugPort) {
  const target = await createPageTarget(debugPort, "about:blank");
  const cdp = new CdpSession(target.webSocketDebuggerUrl);
  await cdp.connect();
  return { cdp, targetId: target.id };
}

// Flex items must keep their content size: an element whose content overflows its own
// visible-overflow box was squeezed or collapsed by its container (e.g. a row-only
// `flex: 1 1 0%` cell stacked into a column, or scroll content shrunk instead of scrolling).
export const COLLAPSED_JS = `((doc) => [...doc.querySelectorAll(".nv")].filter((el) => {
  const cs = doc.defaultView.getComputedStyle(el);
  return !el.classList.contains("nv-s") && cs.overflowY === "visible"
    && !/^(none|inline|contents|table)/.test(cs.display) && el.scrollHeight > el.clientHeight + 1;
}).slice(0, 6).map((el) => (el.dataset.testid || el.textContent.trim().slice(0, 40)) + " " + el.clientHeight + "<" + el.scrollHeight))`;
