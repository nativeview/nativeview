#!/usr/bin/env node
// Verifies that split routes hydrate the server-rendered DOM in place.
// Usage: node e2e/split_routes.mjs [dist dir | deployed origin, e.g. https://nativeview.org] [--jitless]
// --jitless runs Chrome without WebAssembly, so the site must boot its JS engine (`build --web-engine dual`).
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
  ["/docs/guides/local-first-crdt/", ["pg_systems"]],
  ["/docs/guides/primitives/", ["pg_controls", "pg_systems"]],
]);
// Demos here wait for interaction, so the script starts hydration itself.
const onDemandRoutes = new Set(["/docs/guides/primitives/"]);

const jitless = process.argv.includes("--jitless");
const engine = jitless ? "js" : "wasm";
// Without a JIT the JS engine takes several seconds to start.
const bootTimeoutMs = jitless ? 90000 : 15000;

/** Packed chunk record of the engine under test. */
const chunkRecord = (manifest, id) => (jitless ? manifest.js_fallback?.chunks : manifest.wasm_chunks)?.[id];

async function openSite(target) {
  if (/^https?:/.test(target)) {
    const { origin, pathname } = new URL(target);
    assert(pathname === "/", `expected a site origin without a path, got ${target}`);
    const res = await fetch(`${origin}/assets.manifest.json`, { signal: AbortSignal.timeout(15000) });
    assert(res.ok, `${origin}/assets.manifest.json returned HTTP ${res.status}`);
    return { origin, manifest: await res.json(), close() {} };
  }
  const distDir = path.resolve(target);
  const manifest = JSON.parse(fs.readFileSync(path.join(distDir, "assets.manifest.json"), "utf8"));
  const { server, port } = await startStaticServer(distDir, "");
  return { origin: `http://127.0.0.1:${port}`, manifest, close: () => server.close() };
}

async function verifySplitRoutes(target) {
  const { origin, manifest, close } = await openSite(target);
  try {
    const chrome = await launchHeadlessChrome(findChromeBinary(), jitless ? ["--js-flags=--jitless"] : []);
    try {
      for (const [route, chunks] of routes) {
        const missingChunks = chunks.filter((chunk) => !chunkRecord(manifest, chunk)?.path);
        assert(
          missingChunks.length === 0,
          `Missing packed chunk(s) for ${route}: ${missingChunks.join(", ")}`,
        );
        const { cdp } = await createPageCdp(chrome.debugPort);
        try {
          const assetUrls = chunks.map((chunk) => new URL(chunkRecord(manifest, chunk).path, origin).href);
          const isDevtoolsRoute = route === "/docs/guides/devtools/";
          await cdp.send("Page.addScriptToEvaluateOnNewDocument", {
            source: `
              window.__SSR_ROOT__ = null;
              window.__SSR_H1__ = null;
              window.__BLANK_FRAME_SEEN__ = false;
              window.__BLANK_FRAME_REASON__ = null;
              window.addEventListener("nv:docs-hydrated", () => {
                window.__CHUNKS_AT_HYDRATION__ = ${JSON.stringify(chunks)}.every((id) => Boolean(document.__nvHost?.isChunkLoaded?.(id)));
              });
              // "interactive" fires before module scripts run, so this captures the SSR DOM.
              document.addEventListener("readystatechange", () => {
                if (document.readyState !== "interactive") return;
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
          if (onDemandRoutes.has(route)) await cdp.eval("void window.__NV_HYDRATE_DOCS__()");
          const perfExpr = assetUrls
            .map((u) => `performance.getEntriesByName(${JSON.stringify(u)}).length > 0`)
            .join(" && ");
          try {
            await cdp.waitFor(
              `window.__NV_DOCS_ERROR__ || (window.__NV_DOCS__ && ${perfExpr})`,
              bootTimeoutMs,
              `hydration and ${engine} chunk fetch for ${route} (${chunks.join(", ")})`,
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
            chunksLoaded: window.__CHUNKS_AT_HYDRATION__ === true,
            engine: globalThis.__nvWebEngine || "wasm",
            wasmFetches: performance.getEntriesByType("resource").map((e) => e.name).filter((n) => n.split("?")[0].endsWith(".wasm")),
          }))()`);
          assert(!report.error, `${route} hydration failed: ${report.error}`);
          assert(report.hydrated, `${route} expected hydrated=true`);
          assert(report.engine === engine, `${route} expected the ${engine} engine, got ${report.engine}`);
          assert(
            !jitless || report.wasmFetches.length === 0,
            `${route} fetched WASM without WebAssembly: ${report.wasmFetches.join(", ")}`,
          );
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

          if (route === "/examples/") {
            const hasDevtoolsTab = await cdp.eval(
              `!!document.querySelector('[data-testid="examples-pg-tab-devtools-sandbox"]')`,
            );
            assert(hasDevtoolsTab, `/examples/ missing DevTools playground tab after hydration`);
            await cdp.eval(`document.querySelector('[data-testid="examples-pg-tab-devtools-sandbox"]').click()`);
            await cdp.waitFor(
              `!!document.querySelector('[data-testid="pg-devtools-root"]')`,
              bootTimeoutMs,
              `/examples/ lazy pg_devtools tab activation`,
            );
          }

          const errors = [...cdp.pageErrors, ...cdp.consoleErrors];
          assert(errors.length === 0, `${route} browser errors: ${errors.join(" | ")}`);
          console.log(
            `Verified ${route} [${engine}] (${chunks.join(", ")}): adopted=${report.adopted}, mismatches=0, replaced=0, blankFrames=0`,
          );
        } finally {
          cdp.close();
        }
      }
    } finally {
      if (chrome.proc.exitCode === null && chrome.proc.signalCode === null) {
        const exited = once(chrome.proc, "exit");
        chrome.proc.kill("SIGTERM");
        await exited;
      }
      fs.rmSync(chrome.userDataDir, { recursive: true, force: true, maxRetries: 3 });
    }
  } finally {
    close();
  }
}

verifySplitRoutes(process.argv.slice(2).find((arg) => !arg.startsWith("--")) ?? "dist/docs").catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
