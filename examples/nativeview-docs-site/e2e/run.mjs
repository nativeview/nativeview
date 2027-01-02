#!/usr/bin/env node
/**
 * Self-contained headless Chrome CDP E2E & visual QA harness for `examples/nativeview-docs-site`.
 *
 * Zero external npm dependencies: uses Node built-ins (`http`, `fs`, `path`, `os`, `child_process`,
 * global `WebSocket`, global `fetch`) + local Chrome/Chromium `--headless=new`.
 *
 * Usage:
 *   node examples/nativeview-docs-site/e2e/run.mjs [distDir] [--shots-dir /tmp/nv-docs-shots]
 *     [--base-path /prefix]
 */

import fs from "node:fs";
import path from "node:path";
import { runThemeScenarios } from "./theme.mjs";
import { runRemoteFailureScenarios } from "./remote_failures.mjs";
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
  stopChrome,
} from "./suites/harness.mjs";
import { runSsrAndHydrationSuites } from "./suites/ssr_and_hydration.mjs";
import { runMobileAndLayoutSuites } from "./suites/mobile_and_layout.mjs";

async function run() {
  const { distDir, shotsDir, basePath } = parseArgs(process.argv.slice(2));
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
    await runRemoteFailureScenarios({ createPageCdp, debugPort: chrome.debugPort, origin, shotsDir, path, assert });
    await runIslandScenarios({ createPageCdp, debugPort: chrome.debugPort, origin, assert });
    await runMotionStageScenarios({ createPageCdp, debugPort: chrome.debugPort, origin, shotsDir, path, assert });
    await runNativeControlsScenarios({ createPageCdp, debugPort: chrome.debugPort, origin, shotsDir, path, assert });

    console.log("==> [4/4] ALL HEADLESS CHROME LANDING + DOCS E2E CHECKS PASSED!");
  } finally {
    await stopChrome(chrome);
    server.close();
  }
}

run().catch((err) => {
  console.error(err?.stack || String(err));
  process.exit(1);
});
