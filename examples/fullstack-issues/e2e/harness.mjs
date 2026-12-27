/**
 * Zero-dependency Headless Chrome CDP + process harness for `examples/fullstack-issues/e2e`:
 * Chrome discovery/launch, a minimal CDP client, the CORS/FetchTransport probe server, and the
 * issues server launcher (`NV_ISSUES_TEST_HOOKS=1`).
 */

import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { spawn, spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import {
  CdpClient,
  capturePng as captureSharedPng,
  connectFirstPage,
  evalJs,
  findChromeBinary,
  launchHeadlessChrome as launchSharedChrome,
  navigateAndWait,
  pollUntil,
  sleep,
  stopChrome,
  waitForEvent,
} from "../../../scripts/e2e/chrome_cdp.mjs";

export { CdpClient, evalJs, findChromeBinary, navigateAndWait, sleep, stopChrome, waitForEvent };

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
export const REPO_ROOT = path.resolve(__dirname, "../../..");
export const WEB_SHELL_DIR = path.join(REPO_ROOT, "hosts/web-shell");
export const ISSUES_PKG_DIR = path.join(WEB_SHELL_DIR, "pkg/issues");
export const COMMENTS_RPC = "/rpc/issues.v1.Comments/List";
export const STATS_RPC = "/rpc/issues.v1.Stats/Get";

/** JS predicate source: element exists and has a laid-out box. */
export const visibleJs = (sel) =>
  `(() => { const el = document.querySelector(${JSON.stringify(sel)}); return Boolean(el && el.getBoundingClientRect().height > 0); })`;

export function assert(cond, msg) {
  if (!cond) throw new Error(msg);
}

export function parseArgs(argv) {
  let screenshotDir = "";
  let skipBuild = false;
  let releaseWasm = false;
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--screenshot-dir") {
      screenshotDir = argv[++i] || "";
    } else if (a === "--no-build") {
      skipBuild = true;
    } else if (a === "--release") {
      releaseWasm = true;
    } else if (a === "-h" || a === "--help") {
      console.log(
        "Usage: node examples/fullstack-issues/e2e/run.mjs [--screenshot-dir <dir>] [--no-build] [--release]"
      );
      process.exit(0);
    } else {
      throw new Error(`Unknown arg: ${a}`);
    }
  }
  return { screenshotDir, skipBuild, releaseWasm };
}

export function runChecked(cmd, args, cwd = REPO_ROOT, extraEnv = null) {
  console.log(`==> ${cmd} ${args.join(" ")}`);
  const env = extraEnv ? { ...process.env, ...extraEnv } : process.env;
  const r = spawnSync(cmd, args, { cwd, env, stdio: "inherit" });
  if (r.status !== 0) {
    throw new Error(`Command failed (${r.status}): ${cmd} ${args.join(" ")}`);
  }
}

export function startProbeServer(issuesPkgDir) {
  const timeoutAbortedCount = { value: 0 };
  const dropAbortedCount = { value: 0 };
  const pkgRootPrefix = issuesPkgDir.endsWith(path.sep) ? issuesPkgDir : issuesPkgDir + path.sep;
  const corsHeaders = {
    "Access-Control-Allow-Origin": "*",
    "Access-Control-Allow-Methods": "POST, OPTIONS",
    "Access-Control-Allow-Headers": "content-type, authorization, x-nv-csrf",
    "Access-Control-Expose-Headers": "nv-error-kind, nv-invalidate",
  };
  const MIME = {
    ".html": "text/html; charset=utf-8",
    ".js": "application/javascript; charset=utf-8",
    ".wasm": "application/wasm",
    ".json": "application/json; charset=utf-8",
  };

  return new Promise((resolve, reject) => {
    const server = http.createServer((req, res) => {
      const url = new URL(req.url || "/", "http://127.0.0.1");
      const p = url.pathname;

      if (req.method === "OPTIONS") {
        res.writeHead(204, corsHeaders);
        res.end();
        return;
      }

      if (p === "/cors-runner") {
        res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
        res.end(`<!doctype html><html><body><div id="cors-root">CORS Runner</div></body></html>`);
        return;
      }

      if (p.startsWith("/pkg/issues/")) {
        const rel = p.slice("/pkg/issues/".length);
        const abs = path.resolve(issuesPkgDir, rel);
        if (!abs.startsWith(pkgRootPrefix) || !fs.existsSync(abs) || !fs.statSync(abs).isFile()) {
          res.writeHead(404);
          res.end("Not Found");
          return;
        }
        const ext = path.extname(abs);
        res.writeHead(200, { "Content-Type": MIME[ext] || "application/octet-stream" });
        fs.createReadStream(abs).pipe(res);
        return;
      }

      if (p === "/probe/rpc/probe.v1.Test/Ok") {
        // Return valid CBOR u64(42) = 0x18 0x2a + Nv-Invalidate tag.
        res.writeHead(200, {
          ...corsHeaders,
          "Content-Type": "application/cbor",
          "Nv-Invalidate": "0000000000000007,000000000000002a",
        });
        res.end(Buffer.from([0x18, 0x2a]));
        return;
      }

      if (p === "/probe/rpc/probe.v1.Test/StreamOversize") {
        res.writeHead(200, {
          ...corsHeaders,
          "Content-Type": "application/cbor",
          "Transfer-Encoding": "chunked",
        });
        let sent = 0;
        const iv = setInterval(() => {
          if (res.destroyed || sent >= 8) {
            clearInterval(iv);
            if (!res.destroyed) res.end();
            return;
          }
          sent++;
          res.write(Buffer.alloc(1024, 0x41));
        }, 5);
        req.on("close", () => clearInterval(iv));
        return;
      }

      if (p === "/probe/rpc/probe.v1.Test/ContentLengthOversize") {
        res.writeHead(200, {
          ...corsHeaders,
          "Content-Type": "application/cbor",
          "Content-Length": "9999999",
        });
        res.write(Buffer.alloc(64, 0x42));
        return;
      }

      if (p === "/probe/rpc/probe.v1.Test/Redirect") {
        res.writeHead(302, {
          ...corsHeaders,
          Location: "/probe/rpc/probe.v1.Test/Ok",
        });
        res.end();
        return;
      }

      if (p === "/probe/rpc/probe.v1.Test/SlowTimeout" || p === "/probe/rpc/probe.v1.Test/SlowDrop") {
        const isDrop = p.endsWith("/SlowDrop");
        const t = setTimeout(() => {
          if (!res.destroyed) {
            res.writeHead(200, { ...corsHeaders, "Content-Type": "application/cbor" });
            res.end(Buffer.from([0x01]));
          }
        }, 5000);
        res.on("close", () => {
          clearTimeout(t);
          if (!res.writableEnded) {
            if (isDrop) dropAbortedCount.value++;
            else timeoutAbortedCount.value++;
          }
        });
        return;
      }

      res.writeHead(404, corsHeaders);
      res.end("Not Found");
    });
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const addr = server.address();
      resolve({ server, port: addr.port, timeoutAbortedCount, dropAbortedCount });
    });
  });
}

export function startIssuesServer(binPath, wasmDir, corsOrigin) {
  return new Promise((resolve, reject) => {
    const env = {
      ...process.env,
      NV_ISSUES_BIND: "127.0.0.1:0",
      NV_ISSUES_WASM_DIR: wasmDir,
      NV_ISSUES_TEST_HOOKS: "1",
    };
    if (corsOrigin) {
      env.NV_ISSUES_CORS_ORIGIN = corsOrigin;
    }
    const proc = spawn(binPath, [], {
      cwd: REPO_ROOT,
      env,
      stdio: ["ignore", "pipe", "pipe"],
    });
    let out = "";
    let err = "";
    let settled = false;
    const timer = setTimeout(() => {
      if (!settled) {
        settled = true;
        try { proc.kill("SIGKILL"); } catch {}
        reject(new Error(`Timed out starting issues server.\nstdout:\n${out}\nstderr:\n${err}`));
      }
    }, 15000);

    proc.stdout.on("data", (chunk) => {
      out += chunk.toString("utf8");
      const m = out.match(/listening on http:\/\/127\.0\.0\.1:(\d+)/);
      if (m && !settled) {
        settled = true;
        clearTimeout(timer);
        resolve({ proc, port: Number(m[1]), getLogs: () => ({ out, err }) });
      }
    });
    proc.stderr.on("data", (chunk) => {
      err += chunk.toString("utf8");
    });
    proc.on("exit", (code, sig) => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        reject(new Error(`issues server exited early (${code}/${sig}).\nstdout:\n${out}\nstderr:\n${err}`));
      }
    });
  });
}

export function launchHeadlessChrome(chromeBin, extraArgs = []) {
  return launchSharedChrome(chromeBin, {
    profilePrefix: "nv-issues-e2e-chrome-",
    windowSize: "1280,840",
    extraArgs,
  });
}

export async function waitFor(cdp, desc, fnSrc, timeoutMs = 15000) {
  try {
    await pollUntil(desc, () => evalJs(cdp, `Boolean((${fnSrc})())`), {
      timeoutMs,
      intervalMs: 40,
      swallowErrors: true,
    });
  } catch (err) {
    const snap = await evalJs(
      cdp,
      `({ url: location.href, text: document.body?.innerText?.slice(0, 600), html: document.body?.innerHTML?.slice(0, 600) })`
    ).catch(() => null);
    throw new Error(`${err.message}\nSnapshot: ${JSON.stringify(snap, null, 2)}`);
  }
}

export async function openTab(debugPort) {
  const cdp = await connectFirstPage(debugPort);
  await cdp.send("Page.enable");
  await cdp.send("Runtime.enable");
  await cdp.send("Network.enable");
  await cdp.send("Log.enable");
  await cdp.send("Audits.enable");
  return cdp;
}

const CSP_BINDING = "__nvReportCspViolation";

/**
 * Records CSP violations through three independent channels, so a silent regression in one
 * (e.g. Chrome moving console CSP messages) cannot hide a violation:
 * - `audits`: `Audits.issueAdded` `ContentSecurityPolicyIssue` (also fires with JS disabled),
 * - `listener`: an in-page `securitypolicyviolation` listener installed on every new document
 *   (CDP-injected, so the page's own strict CSP never blocks it) reporting via a CDP binding,
 * - `log`: `Log.entryAdded` `security`-source / CSP console entries.
 */
export async function watchCspViolations(cdp) {
  const audits = [];
  const listener = [];
  const log = [];
  cdp.on("Audits.issueAdded", ({ issue }) => {
    if (issue.code !== "ContentSecurityPolicyIssue") return;
    const d = issue.details.contentSecurityPolicyIssueDetails || {};
    const line = `${d.contentSecurityPolicyViolationType} ${d.violatedDirective} ${d.blockedURL ?? ""}`;
    console.error("  [CSP audit]", line);
    audits.push(line);
  });
  cdp.on("Runtime.bindingCalled", ({ name, payload }) => {
    if (name !== CSP_BINDING) return;
    console.error("  [CSP listener]", payload);
    listener.push(payload);
  });
  cdp.on("Log.entryAdded", ({ entry }) => {
    if (entry.source !== "security" && !/Content Security Policy/i.test(entry.text)) return;
    console.error("  [CSP log]", entry.text);
    log.push(entry.text);
  });
  await cdp.send("Runtime.addBinding", { name: CSP_BINDING });
  await cdp.send("Page.addScriptToEvaluateOnNewDocument", {
    source: `addEventListener("securitypolicyviolation", (e) => {
      globalThis.${CSP_BINDING}?.(JSON.stringify({ directive: e.violatedDirective,
        blocked: e.blockedURI, source: e.sourceFile, line: e.lineNumber, sample: e.sample }));
    }, true);`,
  });
  return {
    audits,
    listener,
    log,
    counts: () => ({ audits: audits.length, listener: listener.length, log: log.length }),
    clear() {
      audits.length = 0;
      listener.length = 0;
      log.length = 0;
    },
  };
}

/** Polls a Node-side `predicate` (e.g. over recorded CDP events) until true or `timeoutMs`. */
export async function waitUntil(desc, predicate, timeoutMs = 15000) {
  await pollUntil(desc, predicate, { timeoutMs, intervalMs: 40 });
}

/** JS source counting `selector` matches across the document and every open shadow root. */
export const deepCountJs = (selector) => `(() => {
  let n = 0;
  const walk = (root) => {
    n += root.querySelectorAll(${JSON.stringify(selector)}).length;
    for (const el of root.querySelectorAll("*")) if (el.shadowRoot) walk(el.shadowRoot);
  };
  walk(document);
  return n;
})()`;

/**
 * Navigates to `url` and resolves with the main document's `{ status, headers }` (lowercased
 * header names). With `waitLoad: false` it resolves on response headers only, so it works while
 * a streaming SSR response is still held open by the server.
 */
export async function navigateDocument(cdp, url, { waitLoad = true, timeoutMs = 15000 } = {}) {
  const docResponse = waitForEvent(
    cdp,
    "Network.responseReceived",
    (p) => p.type === "Document" && p.response.url === url,
    timeoutMs,
    `document response for ${url}`
  );
  const loaded = waitLoad
    ? waitForEvent(cdp, "Page.loadEventFired", () => true, timeoutMs, `Page.loadEventFired on ${url}`)
    : null;
  try {
    await cdp.send("Page.navigate", { url });
    const { response } = await docResponse.promise;
    if (loaded) await loaded.promise;
    const headers = Object.fromEntries(
      Object.entries(response.headers).map(([k, v]) => [k.toLowerCase(), v])
    );
    return { status: response.status, headers };
  } catch (err) {
    docResponse.cancel();
    loaded?.cancel();
    throw err;
  }
}

export async function setInputValue(cdp, selector, value) {
  await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      if (!el) throw new Error("Missing input: " + ${JSON.stringify(selector)});
      el.focus();
      el.value = ${JSON.stringify(value)};
      el.dispatchEvent(new Event("input", { bubbles: true }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
    })()`
  );
}

export async function capturePng(cdp, filePath) {
  await captureSharedPng(cdp, filePath);
  console.log(`  [screenshot] ${filePath}`);
}

