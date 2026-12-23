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
  ["/", ["docs_landing"]],
  ["/download/", ["docs_download"]],
  ["/examples/", ["docs_examples", "pg_systems"]],
  ["/benchmarks/", ["docs_benchmarks"]],
  ["/progress/", ["docs_progress"]],
  ["/docs/guides/devtools/", ["pg_devtools"]],
]);

async function verifySplitRoutes(distDir) {
  const manifest = JSON.parse(fs.readFileSync(path.join(distDir, "assets.manifest.json"), "utf8"));
  const chrome = await launchHeadlessChrome(findChromeBinary());
  try {
    const { server, port } = await startStaticServer(distDir, "");
    try {
      for (const [route, chunks] of routes) {
        const missingChunks = chunks.filter((chunk) => !manifest.wasm_chunks?.[chunk]?.path);
        if (route === "/docs/guides/devtools/" && missingChunks.includes("pg_devtools")) {
          // Optional only when the docs binary was explicitly compiled with `--no-default-features --features web`.
          continue;
        }
        assert(
          missingChunks.length === 0,
          `Missing packed chunk(s) for ${route}: ${missingChunks.join(", ")}`,
        );
        const { cdp } = await createPageCdp(chrome.debugPort);
        try {
          const origin = `http://127.0.0.1:${port}`;
          const assetUrls = chunks.map((chunk) => new URL(manifest.wasm_chunks[chunk].path, origin).href);
          const isDevtoolsRoute = route === "/docs/guides/devtools/";
          await cdp.send("Page.addScriptToEvaluateOnNewDocument", {
            source: `
              window.__SSR_ROOT__ = null;
              window.__SSR_H1__ = null;
              window.__BLANK_FRAME_SEEN__ = false;
              window.__BLANK_FRAME_REASON__ = null;
              document.addEventListener("DOMContentLoaded", () => {
                window.__SSR_ROOT__ = document.querySelector('#app [data-nv-id="1"]');
                window.__SSR_H1__ = document.querySelector('#app h1');
                const app = document.getElementById("app");
                const hadMain = Boolean(document.querySelector('#app main, #app [role="main"]'));
                const isDevtoolsRoute = ${JSON.stringify(isDevtoolsRoute)};
                const flagBlank = (reason) => {
                  if (!window.__BLANK_FRAME_SEEN__) {
                    window.__BLANK_FRAME_SEEN__ = true;
                    window.__BLANK_FRAME_REASON__ = reason;
                  }
                };
                const checkLive = () => {
                  if (window.__BLANK_FRAME_SEEN__) return;
                  if (!app || app.childElementCount === 0 || (app.textContent || "").trim().length === 0) {
                    flagBlank("#app dropped to empty");
                    return;
                  }
                  if (window.__SSR_H1__ && !window.__SSR_H1__.isConnected) {
                    flagBlank("SSR <h1> disconnected during hydration");
                    return;
                  }
                  const main = document.querySelector('#app main, #app [role="main"]');
                  if (hadMain && (!main || main.childElementCount === 0 || (main.textContent || "").trim().length === 0)) {
                    flagBlank("route <main> dropped to empty or detached");
                    return;
                  }
                  if (isDevtoolsRoute) {
                    const demo = document.querySelector('[data-testid="docs-demo-devtools-sandbox"]');
                    if (!demo || demo.childElementCount === 0 || (demo.textContent || "").trim().length === 0) {
                      flagBlank("devtools-sandbox demo dropped to empty or detached");
                      return;
                    }
                  }
                };
                if (app) {
                  new MutationObserver(checkLive).observe(app, { childList: true, subtree: true });
                }
              });
            `,
          });
          await cdp.navigate(origin + route);
          const perfExpr = assetUrls
            .map((u) => `performance.getEntriesByName(${JSON.stringify(u)}).length > 0`)
            .join(" && ");
          try {
            await cdp.waitFor(
              `window.__NV_DOCS_ERROR__ || (window.__NV_DOCS__ && ${perfExpr})`,
              15000,
              `hydration and WASM chunk fetch for ${route} (${chunks.join(", ")})`,
            );
          } catch (error) {
            const errors = [...cdp.pageErrors, ...cdp.consoleErrors];
            throw new Error(`${error.message}. Browser errors: ${errors.join(" | ") || "none"}`, { cause: error });
          }
          // Wait two frames to catch any delayed fallback/remount flicker.
          await cdp.eval("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))");
          const report = await cdp.eval(`(() => ({
            error: window.__NV_DOCS_ERROR__ || null,
            hydrated: window.__NV_DOCS__?.hydrated ?? false,
            adopted: window.__NV_DOCS__?.adopted_nodes ?? 0,
            mismatches: window.__NV_DOCS__?.mismatches ?? -1,
            replaced: window.__NV_DOCS__?.replaced_nodes ?? -1,
            rootSame: window.__SSR_ROOT__ !== null && window.__SSR_ROOT__ === document.querySelector('#app [data-nv-id="1"]'),
            h1Same: window.__SSR_H1__ !== null && window.__SSR_H1__ === document.querySelector('#app h1'),
            blankFrameSeen: window.__BLANK_FRAME_SEEN__,
            blankFrameReason: window.__BLANK_FRAME_REASON__,
            chunksLoaded: ${JSON.stringify(chunks)}.every((id) => Boolean(document.__nvHost?.isChunkLoaded?.(id))),
          }))()`);
          assert(!report.error, `${route} hydration failed: ${report.error}`);
          assert(report.hydrated, `${route} expected hydrated=true`);
          assert(report.adopted > 50, `${route} expected adopted_nodes > 50, got ${report.adopted}`);
          assert(report.mismatches === 0, `${route} expected 0 hydration mismatches, got ${report.mismatches}`);
          assert(report.replaced === 0, `${route} expected 0 replaced_nodes, got ${report.replaced}`);
          assert(report.rootSame, `${route} SSR root DOM identity was NOT preserved across hydration`);
          assert(report.h1Same, `${route} SSR <h1> DOM identity was NOT preserved across hydration`);
          assert(
            !report.blankFrameSeen,
            `${route} flashed blank during split-chunk hydration (${report.blankFrameReason || "unknown"})`,
          );
          assert(report.chunksLoaded, `${route} initial chunks were not marked loaded before hydration`);

          if (route === "/examples/" && manifest.wasm_chunks?.pg_devtools?.path) {
            const hasDevtoolsTab = await cdp.eval(
              `!!document.querySelector('[data-testid="examples-pg-tab-devtools-sandbox"]')`,
            );
            assert(hasDevtoolsTab, `/examples/ missing DevTools playground tab after hydration`);
            await cdp.eval(`document.querySelector('[data-testid="examples-pg-tab-devtools-sandbox"]').click()`);
            await cdp.waitFor(
              `!!document.querySelector('[data-testid="pg-devtools-root"]')`,
              10000,
              `/examples/ lazy pg_devtools tab activation`,
            );
          }

          const errors = [...cdp.pageErrors, ...cdp.consoleErrors];
          assert(errors.length === 0, `${route} browser errors: ${errors.join(" | ")}`);
          console.log(
            `Verified ${route} (${chunks.join(", ")}): adopted=${report.adopted}, mismatches=0, replaced=0, blankFrames=0`,
          );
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
