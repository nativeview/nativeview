#!/usr/bin/env node
import { once } from "node:events";
import fs from "node:fs";
import path from "node:path";
import {
  assert,
  createPageCdp,
  findChromeBinary,
  launchHeadlessChrome,
  startStaticServer,
} from "./suites/harness.mjs";

const routes = new Map([
  ["/download/", "docs_download"],
  ["/examples/", "docs_examples"],
  ["/benchmarks/", "docs_benchmarks"],
  ["/progress/", "docs_progress"],
]);

async function verifySplitRoutes(distDir) {
  const manifest = JSON.parse(fs.readFileSync(path.join(distDir, "assets.manifest.json"), "utf8"));
  const chrome = await launchHeadlessChrome(findChromeBinary());
  try {
    const { server, port } = await startStaticServer(distDir, "");
    try {
      for (const [route, chunk] of routes) {
        const asset = manifest.wasm_chunks?.[chunk]?.path;
        assert(asset, `Missing packed chunk for ${route} (${chunk})`);
        const { cdp } = await createPageCdp(chrome.debugPort);
        try {
          const origin = `http://127.0.0.1:${port}`;
          const assetUrl = JSON.stringify(new URL(asset, origin).href);
          await cdp.navigate(origin + route);
          try {
            await cdp.waitFor(
              `window.__NV_DOCS_ERROR__ || (window.__NV_DOCS__ && performance.getEntriesByName(${assetUrl}).length > 0)`,
              15000,
              `hydration and WASM chunk fetch for ${route} (${chunk})`,
            );
          } catch (error) {
            const errors = [...cdp.pageErrors, ...cdp.consoleErrors];
            throw new Error(`${error.message}. Browser errors: ${errors.join(" | ") || "none"}`, { cause: error });
          }
          // Wait for the continuation that mounts the view after the fetch.
          await cdp.eval("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))");
          assert(!(await cdp.eval("window.__NV_DOCS_ERROR__")), `${route} hydration failed`);
          const errors = [...cdp.pageErrors, ...cdp.consoleErrors];
          assert(errors.length === 0, `${route} browser errors: ${errors.join(" | ")}`);
          console.log(`Verified ${route} with ${chunk}`);
        } finally {
          cdp.close();
        }
      }
    } finally {
      server.close();
    }
  } finally {
    if (chrome.proc.exitCode === null && chrome.proc.signalCode === null) {
      const exited = once(chrome.proc, "exit");
      chrome.proc.kill("SIGTERM");
      await exited;
    }
    fs.rmSync(chrome.userDataDir, { recursive: true, force: true, maxRetries: 3 });
  }
}

verifySplitRoutes(path.resolve(process.argv[2] ?? "dist/docs")).catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
