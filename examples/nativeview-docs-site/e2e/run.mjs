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

import fs from "node:fs";
import path from "node:path";
import { runThemeScenarios } from "./theme.mjs";
import { runPass2Scenarios } from "./pass2.mjs";
import { runIslandScenarios } from "./islands.mjs";
import { runMotionStageScenarios } from "./motion_stage.mjs";
import { runNativeControlsScenarios } from "./native_controls.mjs";
import {
  assert,
  createPageCdp,
  findChromeBinary,
  launchHeadlessChrome,
  parseArgs,
  startStaticServer,
} from "./suites/harness.mjs";
import { runSsrAndHydrationSuites } from "./suites/ssr_and_hydration.mjs";
import { runMobileAndLayoutSuites } from "./suites/mobile_and_layout.mjs";
import { runLiveExamplesSuite } from "./suites/live.mjs";

async function run() {
  const { distDir, shotsDir, basePath, allowExampleFallback } = parseArgs(process.argv.slice(2));
  assert(fs.existsSync(path.join(distDir, "index.html")), `Missing ${distDir}/index.html`);
  fs.mkdirSync(shotsDir, { recursive: true });

  const chromeBin = findChromeBinary();
  const { server, port } = await startStaticServer(distDir, basePath);
  const origin = `http://127.0.0.1:${port}${basePath}`;
  const chrome = await launchHeadlessChrome(chromeBin);

  try {
    await runSsrAndHydrationSuites({ debugPort: chrome.debugPort, origin, shotsDir });
    await runMobileAndLayoutSuites({ debugPort: chrome.debugPort, origin, shotsDir });

    await runPass2Scenarios({ createPageCdp, debugPort: chrome.debugPort, origin, shotsDir, path, assert });
    await runThemeScenarios({ createPageCdp, debugPort: chrome.debugPort, origin, shotsDir, path, assert });
    await runIslandScenarios({ createPageCdp, debugPort: chrome.debugPort, origin, assert });
    await runMotionStageScenarios({ createPageCdp, debugPort: chrome.debugPort, origin, shotsDir, path, assert });
    await runNativeControlsScenarios({ createPageCdp, debugPort: chrome.debugPort, origin, shotsDir, path, assert });

    const examplesLive = await runLiveExamplesSuite({
      debugPort: chrome.debugPort,
      origin,
      distDir,
      shotsDir,
      allowExampleFallback,
    });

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
