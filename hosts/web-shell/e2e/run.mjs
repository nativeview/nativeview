#!/usr/bin/env node
/**
 * Self-contained headless Chrome CDP E2E suite for `hosts/web-shell` (Web WASM).
 *
 * Zero external npm dependencies: uses Node built-ins (`http`, `fs`, `child_process`,
 * global `WebSocket`, global `fetch`) + local Chrome/Chromium `--headless=new`.
 *
 * Usage:
 *   node hosts/web-shell/e2e/run.mjs [--screenshot /tmp/nv_web_studio_e2e.png] [--rebuild] [--dev]
 */

import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import {
  connectFirstPage,
  evalJs,
  findChromeBinary,
  launchHeadlessChrome,
  startStaticServer,
  stopChrome,
} from "./cdp.mjs";
import {
  WEB_SHELL_DIR,
  clickElement,
  pressKey,
  stopChildProcess,
  typeIntoInput,
  waitForCondition,
} from "./helpers.mjs";
import { capturePng } from "./kitchen_sink/behavioral.mjs";
import { onlySuite } from "./only_suites.mjs";
import { runPairAndSsrSuites } from "./studio/pair_and_ssr.mjs";
import { runHostServicesSuite, runInspectorAndPanicProbe } from "./studio/services.mjs";
import { runSsgSnapshotSuite } from "./studio/ssg_snapshot.mjs";
import { runStudioDesktopAndResponsiveSuites } from "./studio/desktop.mjs";
import { runKitchenSinkAndStudioViewSuites } from "./studio/views.mjs";

const PKG_DIR = path.join(WEB_SHELL_DIR, "pkg");
// hosts/web-shell/build.sh bundles: one production bundle per app + the dev bundle (pairing, probes).
const BUNDLES = ["studio", "kitchen-sink", "dev"];

function parseArgs(argv) {
  let screenshotPath = "/tmp/nv_web_studio_e2e.png";
  let rebuild = false;
  let devBuild = false;
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--screenshot") {
      if (i + 1 >= argv.length) {
        throw new Error("--screenshot requires a file path");
      }
      screenshotPath = argv[++i];
    } else if (arg === "--no-screenshot") {
      screenshotPath = "";
    } else if (arg === "--rebuild") {
      rebuild = true;
    } else if (arg === "--dev") {
      devBuild = true;
    } else if (arg === "-h" || arg === "--help") {
      console.log(
        "Usage: node hosts/web-shell/e2e/run.mjs [--screenshot <out.png>] [--no-screenshot] [--rebuild] [--dev]"
      );
      process.exit(0);
    } else {
      throw new Error(`Unknown argument: ${arg}`);
    }
  }
  return { screenshotPath, rebuild, devBuild };
}

/** The entry files `build.sh` published for `bundle` (`pkg/<bundle>/<hash>/...`), or null. */
function bundleFiles(bundle) {
  const dir = path.join(PKG_DIR, bundle);
  try {
    const manifest = JSON.parse(fs.readFileSync(path.join(dir, "manifest.json"), "utf8"));
    const files = { js: path.join(dir, manifest.js), wasm: path.join(dir, manifest.wasm) };
    return fs.existsSync(files.js) && fs.existsSync(files.wasm) ? files : null;
  } catch {
    return null;
  }
}

/** Bundles this run loads (only the selected suite's bundle(s) under `NV_E2E_ONLY`). */
function neededBundles() {
  const only = onlySuite();
  if (!only) return BUNDLES;
  return only.bundles || [only.bundle];
}

/**
 * Every bundle (studio and counter included, which carry no test hook) installs the console panic
 * hook at instantiation: the wasm exports the `#[wasm_bindgen(start)]` entry and carries the hook's
 * `[NV Web Panic]` prefix.
 */
function assertPanicHookInEveryBundle() {
  for (const bundle of neededBundles()) {
    const bytes = fs.readFileSync(bundleFiles(bundle).wasm);
    const exports = WebAssembly.Module.exports(new WebAssembly.Module(bytes)).map((e) => e.name);
    if (!exports.includes("__wbindgen_start") || !bytes.includes("[NV Web Panic]")) {
      throw new Error(`pkg/${bundle} does not install the panic hook at start (exports: ${exports.length})`);
    }
  }
}

function ensureWasmBuilt(rebuild, devBuild) {
  const needed = neededBundles();
  const built = needed.every((bundle) => bundleFiles(bundle) !== null);
  if (!rebuild && built) {
    return;
  }
  const buildScript = path.join(WEB_SHELL_DIR, "build.sh");
  const args = [...(devBuild ? ["--dev"] : []), ...(needed === BUNDLES ? [] : needed)];
  console.log(`==> Building Web WASM bundle via ${buildScript} ${args.join(" ")}...`);
  const res = spawnSync(buildScript, args, { stdio: "inherit" });
  if (res.status !== 0) {
    throw new Error(`hosts/web-shell/build.sh failed with exit code ${res.status}`);
  }
}

async function main() {
  const { screenshotPath, rebuild, devBuild } = parseArgs(process.argv.slice(2));
  ensureWasmBuilt(rebuild, devBuild);
  assertPanicHookInEveryBundle();
  const chromeBin = findChromeBinary();

  const { server, port } = await startStaticServer(WEB_SHELL_DIR);
  const baseUrl = `http://127.0.0.1:${port}`;
  let chrome = null;
  let cdp = null;
  let pairServer = null;

  const cleanup = async () => {
    try {
      cdp?.close();
    } catch {}
    await stopChildProcess(pairServer?.proc);
    pairServer = null;
    await stopChrome(chrome);
    await new Promise((resolve) => server.close(() => resolve()));
  };

  process.on("SIGINT", async () => {
    await cleanup();
    process.exit(130);
  });
  process.on("SIGTERM", async () => {
    await cleanup();
    process.exit(143);
  });

  try {
    console.log(`==> Serving ${WEB_SHELL_DIR} at ${baseUrl}`);
    console.log(`==> Launching headless Chrome: ${chromeBin}`);
    chrome = await launchHeadlessChrome(chromeBin);

    cdp = await connectFirstPage(chrome);

    const errors = [];
    const consoleLogs = [];
    let allowExpectedOfflineWasmError = false;

    cdp.on("Runtime.exceptionThrown", (params) => {
      const details = params.exceptionDetails || {};
      const msg = details.exception?.description || details.text || JSON.stringify(details);
      errors.push(`[exception] ${msg}`);
    });
    cdp.on("Runtime.consoleAPICalled", (params) => {
      const text = (params.args || [])
        .map((a) => (a.value !== undefined ? String(a.value) : a.description || a.type))
        .join(" ");
      consoleLogs.push(`[console.${params.type}] ${text}`);
      if (params.type === "error" || params.type === "assert") {
        if (allowExpectedOfflineWasmError && text.includes("[NV Web] Boot failed:")) {
          return;
        }
        errors.push(`[console.${params.type}] ${text}`);
      }
      if (text.includes("[NV Web Panic]") || text.includes("panicked at")) {
        errors.push(`[wasm-panic] ${text}`);
      }
    });
    cdp.on("Log.entryAdded", (params) => {
      const entry = params.entry || {};
      if (entry.level === "error") {
        if (
          allowExpectedOfflineWasmError &&
          (String(entry.url || "").endsWith(".wasm") ||
            String(entry.text || "").includes("ERR_BLOCKED_BY_CLIENT") ||
            String(entry.text || "").includes("Failed to load resource"))
        ) {
          return;
        }
        errors.push(`[log.error:${entry.source || "unknown"}] ${entry.text}`);
      }
    });

    await cdp.send("Page.enable");
    await cdp.send("Runtime.enable");
    await cdp.send("Log.enable");
    // A wasm panic's stack is mostly wasm frames: V8's default 10-frame limit cuts off the JS
    // caller that crossed into Rust, which is the frame that explains the panic.
    await cdp.send("Page.addScriptToEvaluateOnNewDocument", { source: "Error.stackTraceLimit = 200;" });
    // `NV_E2E_CPU_THROTTLE=<rate>` slows the page's main thread by `rate`x, reproducing loaded-machine
    // task interleavings (late DOM events, missed frames) on an idle one.
    const cpuThrottle = Number(process.env.NV_E2E_CPU_THROTTLE || 1);
    if (cpuThrottle > 1) await cdp.send("Emulation.setCPUThrottlingRate", { rate: cpuThrottle });
    await cdp.send("Emulation.setDeviceMetricsOverride", {
      width: 1280,
      height: 800,
      deviceScaleFactor: 2,
      mobile: false,
    });

    const only = onlySuite();
    if (only) {
      await cdp.send("Page.navigate", { url: `${baseUrl}/${only.url}` });
      await waitForCondition(cdp, `${only.name}: app mounted`, only.ready);
      const qaDir = process.env.NV_KS_QA_DIR || "";
      try {
        await only.run({ cdp, baseUrl, evalJs, waitForCondition, clickElement, pressKey, typeIntoInput, capturePng, qaDir });
      } catch (err) {
        console.error(`CONSOLE ERRORS (${errors.length}):\n${errors.join("\n")}`);
        throw err;
      }
      if (errors.length > 0) {
        throw new Error(`Browser console/runtime errors detected (${errors.length}):\n${errors.join("\n")}`);
      }
      console.log(`==> NV_E2E_ONLY=${only.name} E2E PASSED (0 console errors)`);
      return;
    }

    await runStudioDesktopAndResponsiveSuites({ cdp, baseUrl, screenshotPath });
    await runKitchenSinkAndStudioViewSuites({ cdp, baseUrl });
    const { nvBin } = await runPairAndSsrSuites({
      cdp,
      baseUrl,
      setPairServer: (s) => {
        pairServer = s;
      },
    });
    await runSsgSnapshotSuite({
      cdp,
      nvBin,
      setAllowExpectedOfflineWasmError: (v) => {
        allowExpectedOfflineWasmError = v;
      },
    });
    await runHostServicesSuite({ cdp, baseUrl });

    if (errors.length > 0) {
      throw new Error(
        `Browser console/runtime errors detected (${errors.length}):\n${errors.join("\n")}`
      );
    }

    await runInspectorAndPanicProbe({ cdp, baseUrl, consoleLogs, devBuild });

    console.log(`==> ALL 8 WEB WASM + LIVE PAIR + SSR/HYDRATION + 0MS SNAPSHOT E2E SUITES PASSED (0 console errors and 0 WASM panics before the deliberate panic probe)`);
  } finally {
    await cleanup();
  }
}

main().catch((err) => {
  console.error("E2E FAILED:", err?.stack || err);
  process.exit(1);
});
