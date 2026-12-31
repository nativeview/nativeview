#!/usr/bin/env node
// Verifies that split routes hydrate the server-rendered DOM in place.
// Usage: node e2e/split_routes.mjs [dist dir | deployed origin, e.g. https://nativeview.org] [--jitless]
// --jitless runs Chrome without WebAssembly, so the site must boot its JS engine (`build --web-engine dual`).
import fs from "node:fs";
import path from "node:path";
import {
  assert,
  createPageCdp,
  findChromeBinary,
  launchHeadlessChrome,
  startStaticServer,
  stopChrome,
} from "./suites/harness.mjs";

const routes = new Map([
  ["/", ["docs_landing"]],
  ["/download/", ["docs_download"]],
  ["/examples/", ["docs_examples", "pg_systems"]],
  ["/benchmarks/", ["docs_benchmarks"]],
  ["/progress/", ["docs_progress"]],
  ["/docs/modules/", ["pg_bento"]],
  ["/docs/guides/devtools/", ["pg_devtools"]],
  ["/docs/guides/local-first-crdt/", ["pg_systems"]],
  ["/docs/guides/primitives/", ["pg_controls", "pg_systems"]],
]);
// Demos here wait for interaction, so the script starts hydration itself.
const onDemandRoutes = new Set(["/docs/guides/primitives/"]);

const jitless = process.argv.includes("--jitless");
// Without a JIT the JS engine takes several seconds to start.
const bootTimeoutMs = jitless ? 90000 : 15000;

/** Packed chunk record of the engine under test. */
const chunkRecord = (manifest, engine, id) => (engine === "js" ? manifest.js_fallback?.chunks : manifest.wasm_chunks)?.[id];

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

async function verifyCrossRouteHandoffs(chrome, origin, engine) {
  // 1. Post-hydration SPA navigation: / -> /docs/modules/ -> /docs/modules/camera/ -> Back -> Back -> /
  // Guards against `$c.__nv_split_table.pg_bento is not a function` and verifies lazy chunk loading.
  {
    const { cdp } = await createPageCdp(chrome.debugPort);
    try {
      await cdp.navigate(`${origin}/`);
      await cdp.waitFor(`window.__NV_DOCS_ERROR__ || window.__NV_DOCS__`, bootTimeoutMs, `SPA base / hydration [${engine}]`);
      assert(!(await cdp.eval(`window.__NV_DOCS_ERROR__ || null`)), `SPA base / error`);

      await cdp.eval(`document.querySelector('[data-testid="landing-cta-modules"]').click()`);
      await cdp.waitFor(
        `location.pathname.startsWith("/docs/modules") && !!document.querySelector('[data-testid="modules-overview-camera-engines"]') && !!document.querySelector('[data-testid="modules-directory-grid"]')`,
        bootTimeoutMs,
        `post-hydration SPA / -> /docs/modules [${engine}]`,
      );
      const loadedBento = await cdp.eval(`Boolean(document.__nvHost?.isChunkLoaded?.("pg_bento"))`);
      assert(loadedBento, `pg_bento chunk must be loaded after SPA nav to /docs/modules [${engine}]`);

      await cdp.eval(`document.querySelector('a[href*="/docs/modules/camera"]').click()`);
      await cdp.waitFor(
        `location.pathname.startsWith("/docs/modules/camera") && (document.querySelector('#app h1')?.textContent || "").length > 0`,
        bootTimeoutMs,
        `post-hydration SPA /docs/modules -> /docs/modules/camera [${engine}]`,
      );

      await cdp.eval(`history.back()`);
      await cdp.waitFor(
        `location.pathname.replace(/\\/+$/, "") === "/docs/modules" && !!document.querySelector('[data-testid="modules-directory-grid"]')`,
        bootTimeoutMs,
        `post-hydration SPA Back -> /docs/modules [${engine}]`,
      );
      await cdp.eval(`history.back()`);
      await cdp.waitFor(
        `location.pathname === "/" && !!document.querySelector('[data-testid="landing-hero-h1"]')`,
        bootTimeoutMs,
        `post-hydration SPA Back -> / [${engine}]`,
      );

      const errors = [...cdp.pageErrors, ...cdp.consoleErrors];
      assert(errors.length === 0, `post-hydration SPA [${engine}] browser errors: ${errors.join(" | ")}`);
      console.log(`Verified post-hydration SPA / -> /docs/modules -> /docs/modules/camera -> Back -> / [${engine}]`);
    } finally {
      cdp.close();
    }
  }

  // 2. Pre-hydration cross-route handoffs (with delayed ViewTransition to catch async swap races):
  //    (a) / -> /docs/modules/ (custom -> split docs route)
  //    (b) / -> /docs/modules/motion/ (custom -> split stage route, plus live preset click)
  //    (c) / -> /docs/getting-started/quickstart/ (custom -> unchunked prose docs route)
  //    (d) Rapid / -> /docs/modules/ -> /docs/modules/motion/ -> Back (/docs/modules/) before hydration
  const preHydCases = [
    {
      name: "/ -> /docs/modules (delayed VT mid-hydration)",
      delayVtMs: 120,
      releaseDuringNav: true,
      steps: [{ click: '[data-testid="landing-cta-modules"]', expectPath: "/docs/modules" }],
      expectChunk: "pg_bento",
      expectSelector: '[data-testid="modules-directory-grid"]',
      expectH1: "Modules",
    },
    {
      name: "/ -> /docs/modules/motion",
      delayVtMs: 0,
      steps: [{ href: "/docs/modules/motion/", expectPath: "/docs/modules/motion" }],
      expectChunk: "pg_motion_stage",
      expectSelector: '[data-testid="pg-mod-motion-root"]',
      clickAfterHydrate: '[data-testid="pg-mod-motion-preset-bouncy"]',
      expectAfterClick: `(document.querySelector('[data-testid="pg-mod-motion-readout"]')?.textContent || "").includes("Bouncy")`,
    },
    {
      name: "/ -> /docs/getting-started/quickstart",
      delayVtMs: 0,
      steps: [{ click: '[data-testid="landing-cta-docs"]', expectPath: "/docs/getting-started/quickstart" }],
      expectChunk: null,
      expectSelector: '[data-testid="docs-article"]',
    },
    {
      name: "rapid / -> /docs/modules -> /docs/modules/motion -> Back",
      delayVtMs: 40,
      steps: [
        { click: '[data-testid="landing-cta-modules"]', wait: false },
        { href: "/docs/modules/motion/", expectPath: "/docs/modules/motion" },
        { click: 'a[href*="/docs/modules"]', href: "/docs/modules/", expectPath: "/docs/modules" },
      ],
      expectChunk: "pg_bento",
      expectSelector: '[data-testid="modules-directory-grid"]',
      expectH1: "Modules",
    },
    {
      name: "popstate Back / -> /docs/modules -> /docs/modules/motion -> Back",
      delayVtMs: 20,
      steps: [
        { click: '[data-testid="landing-cta-modules"]', expectPath: "/docs/modules" },
        { href: "/docs/modules/motion/", expectPath: "/docs/modules/motion" },
        { back: true, expectPath: "/docs/modules" },
      ],
      expectChunk: "pg_bento",
      expectSelector: '[data-testid="modules-directory-grid"]',
      expectH1: "Modules",
    },
  ];

  for (const tc of preHydCases) {
    const { cdp } = await createPageCdp(chrome.debugPort);
    try {
      await cdp.send("Page.addScriptToEvaluateOnNewDocument", {
        source: `
          window.__RELEASE_NAV_MANIFEST__ = null;
          const origFetch = window.fetch.bind(window);
          window.fetch = (input, init) => {
            const url = typeof input === "string" ? input : input?.url || "";
            if (url.includes("manifest.nv-nav")) {
              return new Promise((resolve) => {
                window.__RELEASE_NAV_MANIFEST__ = () => resolve(origFetch(input, init));
              });
            }
            return origFetch(input, init);
          };
          const delayVtMs = ${JSON.stringify(tc.delayVtMs)};
          if (delayVtMs > 0) {
            const nativeSvt = document.startViewTransition?.bind(document);
            document.startViewTransition = (cb) => {
              let resolveUpdate, resolveReady, resolveFinished;
              const updateCallbackDone = new Promise((r) => { resolveUpdate = r; });
              const ready = new Promise((r) => { resolveReady = r; });
              const finished = new Promise((r) => { resolveFinished = r; });
              setTimeout(() => {
                try { cb(); } finally {
                  resolveUpdate();
                  resolveReady();
                  setTimeout(resolveFinished, 20);
                }
              }, delayVtMs);
              return { types: new Set(), updateCallbackDone, ready, finished, skipTransition() {} };
            };
            void nativeSvt;
          }
        `,
      });
      await cdp.navigate(`${origin}/`);
      await cdp.waitFor(`typeof window.__RELEASE_NAV_MANIFEST__ === "function"`, bootTimeoutMs, `manifest gate (${tc.name})`);

      let released = false;
      for (const step of tc.steps) {
        if (step.back) {
          await cdp.eval(`history.back()`);
        } else if (step.href) {
          await cdp.eval(`(() => {
            const a = document.createElement("a");
            a.href = ${JSON.stringify(step.href)};
            document.getElementById("app").appendChild(a);
            a.click();
          })()`);
        } else if (step.click) {
          await cdp.eval(`document.querySelector(${JSON.stringify(step.click)}).click()`);
        }
        if (tc.releaseDuringNav && !released) {
          await cdp.waitFor(`Boolean(document.__nvHost?.nav?.app)`, 3000, `nav pending (${tc.name})`);
          await cdp.eval(`window.__RELEASE_NAV_MANIFEST__()`);
          released = true;
        }
        if (step.wait === false) {
          await new Promise((r) => setTimeout(r, 15));
          continue;
        }
        await cdp.waitFor(
          `!document.__nvHost?.nav?.app && location.pathname.replace(/\\/+$/, "") === ${JSON.stringify(step.expectPath)}`,
          bootTimeoutMs,
          `pre-hydration swap to ${step.expectPath} (${tc.name})`,
        );
      }

      // Release manifest.nv-nav so hydration completes against the swapped destination DOM.
      if (!released) await cdp.eval(`window.__RELEASE_NAV_MANIFEST__()`);
      await cdp.waitFor(`window.__NV_DOCS_ERROR__ || window.__NV_DOCS__`, bootTimeoutMs, `hydration after ${tc.name}`);
      await cdp.eval("new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))");

      const report = await cdp.eval(`(() => ({
        error: window.__NV_DOCS_ERROR__ || null,
        hydrated: window.__NV_DOCS__?.hydrated ?? false,
        adopted: window.__NV_DOCS__?.adopted_nodes ?? 0,
        mismatches: window.__NV_DOCS__?.mismatches ?? -1,
        replaced: window.__NV_DOCS__?.replaced_nodes ?? -1,
        h1Count: document.querySelectorAll('#app h1').length,
        h1Text: document.querySelector('#app h1')?.textContent?.trim() || "",
        hasTarget: Boolean(document.querySelector(${JSON.stringify(tc.expectSelector)})),
        chunkLoaded: ${JSON.stringify(tc.expectChunk)} ? Boolean(document.__nvHost?.isChunkLoaded?.(${JSON.stringify(tc.expectChunk)})) : true,
      }))()`);
      assert(!report.error, `${tc.name} [${engine}] error: ${report.error}`);
      assert(report.hydrated, `${tc.name} [${engine}] expected hydrated=true`);
      assert(report.adopted > 50, `${tc.name} [${engine}] expected adopted > 50, got ${report.adopted}`);
      assert(report.mismatches === 0, `${tc.name} [${engine}] expected 0 mismatches, got ${report.mismatches}`);
      assert(report.replaced === 0, `${tc.name} [${engine}] expected 0 replaced, got ${report.replaced}`);
      assert(report.h1Count === 1, `${tc.name} [${engine}] expected 1 <h1>, got ${report.h1Count}`);
      if (tc.expectH1) assert(report.h1Text === tc.expectH1, `${tc.name} [${engine}] expected h1=${tc.expectH1}, got ${report.h1Text}`);
      assert(report.hasTarget, `${tc.name} [${engine}] missing ${tc.expectSelector}`);
      assert(report.chunkLoaded, `${tc.name} [${engine}] expected chunk ${tc.expectChunk} loaded`);

      if (tc.clickAfterHydrate) {
        await cdp.eval(`document.querySelector(${JSON.stringify(tc.clickAfterHydrate)}).click()`);
        await cdp.waitFor(tc.expectAfterClick, 5000, `live interaction after ${tc.name}`);
      }

      const errors = [...cdp.pageErrors, ...cdp.consoleErrors];
      assert(errors.length === 0, `${tc.name} [${engine}] browser errors: ${errors.join(" | ")}`);
      console.log(`Verified pre-hydration handoff ${tc.name} [${engine}]: adopted=${report.adopted}, mismatches=0, replaced=0`);
    } finally {
      cdp.close();
    }
  }
}

async function verifySplitRoutes(target) {
  const { origin, manifest, close } = await openSite(target);
  const engine = jitless || (!manifest.wasm && Boolean(manifest.js_fallback)) ? "js" : "wasm";
  try {
    const chrome = await launchHeadlessChrome(findChromeBinary(), jitless ? ["--js-flags=--jitless"] : []);
    try {
      for (const [route, chunks] of routes) {
        const missingChunks = chunks.filter((chunk) => !chunkRecord(manifest, engine, chunk)?.path);
        assert(
          missingChunks.length === 0,
          `Missing packed chunk(s) for ${route}: ${missingChunks.join(", ")}`,
        );
        const { cdp } = await createPageCdp(chrome.debugPort);
        try {
          const assetUrls = chunks.map((chunk) => new URL(chunkRecord(manifest, engine, chunk).path, origin).href);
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
      await verifyCrossRouteHandoffs(chrome, origin, engine);
    } finally {
      await stopChrome(chrome);
    }
  } finally {
    close();
  }
}

verifySplitRoutes(process.argv.slice(2).find((arg) => !arg.startsWith("--")) ?? "dist/docs").catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
