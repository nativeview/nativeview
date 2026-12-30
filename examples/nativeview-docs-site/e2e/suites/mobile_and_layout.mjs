import path from "node:path";
import { assert, createPageCdp } from "./harness.mjs";

/**
 * Section 3: Mobile responsive check (390x844), zero-CLS benchmarks hydration,
 * throttled-WASM pre-hydration event replay, desktop SPA navigation, and
 * deep table / inline-code layout audit across 1440 / 1100 / 390px.
 */
export async function runMobileAndLayoutSuites({ debugPort, origin, shotsDir }) {
  console.log("==> [3/4] Verifying mobile 390×844 Landing, zero-flicker /docs/reference/benchmarks, CLS===0, throttled-WASM replay & SPA nav...");
  const { cdp: mobCdp } = await createPageCdp(debugPort);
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
  const { cdp: mobNoJs } = await createPageCdp(debugPort);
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
  const { cdp: mobHyd } = await createPageCdp(debugPort);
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
  await mobHyd.waitFor(
    `typeof window.__NV_HYDRATE_DOCS__ === "function"`,
    8000,
    "mobile benchmarks zero-WASM islands shell ready"
  );
  const coldBench = await mobHyd.eval(`({
    hydrated: !!window.__NV_DOCS__,
    cls: window.__NV_CLS__,
    scrollWidth: document.documentElement.scrollWidth,
  })`);
  assert(!coldBench.hydrated, "prose /docs/reference/benchmarks/ must stay zero-WASM on cold load");
  assert(coldBench.cls < 0.001, `Mobile benchmarks cold-load CLS too high: ${coldBench.cls}`);
  assert(coldBench.scrollWidth <= 390, `Mobile cold-load scrollWidth=${coldBench.scrollWidth}`);
  await mobHyd.eval(`void window.__NV_HYDRATE_DOCS__()`);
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
    const { cdp: rCdp } = await createPageCdp(debugPort);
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
      patterns: [{ urlPattern: "*nativeview_docs_site*.js*", requestStage: "Request" }],
    });
    await rCdp.send("Page.addScriptToEvaluateOnNewDocument", {
      source: `
        window.__NV_HYDRATED_DETAIL__ = null;
        window.addEventListener("nv:docs-hydrated", (ev) => {
          window.__NV_HYDRATED_DETAIL__ = ev.detail;
        });
      `,
    });
    await rCdp.send("Page.navigate", { url: `${origin}/` });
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

  // 3d-bis. Pre-hydration <a href> JS-SPA navigation (zero full reload, same-link dedup,
  //         different-link abort, in-flight fetch reuse on WASM handoff with 0 mismatches)
  {
    const { cdp: navCdp } = await createPageCdp(debugPort);
    await navCdp.setViewport(1440, 900, false, 1);
    const heldWasm = [];
    const heldNav = [];
    let navFetchCount = 0;
    let resolveWasmHeld;
    const wasmHeld = new Promise((r) => { resolveWasmHeld = r; });
    let resolveNavHeld;
    const navHeld = new Promise((r) => { resolveNavHeld = r; });

    navCdp.ws.addEventListener("message", (ev) => {
      const msg = JSON.parse(typeof ev.data === "string" ? ev.data : ev.data.toString());
      if (msg.method === "Fetch.requestPaused") {
        const url = msg.params.request.url;
        const reqId = msg.params.requestId;
        if (/nativeview_docs_site(?:\.[0-9a-f]+)?\.js/.test(url)) {
          heldWasm.push(reqId);
          if (resolveWasmHeld) { resolveWasmHeld(); resolveWasmHeld = null; }
        } else if (!url.includes("/data/") && /\/progress\/?(?:$|[?#])/.test(url)) {
          navFetchCount += 1;
          heldNav.push(reqId);
          if (resolveNavHeld) { resolveNavHeld(); resolveNavHeld = null; }
        } else {
          navCdp.send("Fetch.continueRequest", { requestId: reqId }).catch(() => {});
        }
      }
    });

    await navCdp.send("Fetch.enable", {
      patterns: [
        { urlPattern: "*nativeview_docs_site*.js*", requestStage: "Request" },
        { urlPattern: `${origin}/progress*`, requestStage: "Request" },
      ],
    });
    await navCdp.send("Page.addScriptToEvaluateOnNewDocument", {
      source: `
        window.__NV_HYDRATED_DETAIL__ = null;
        window.addEventListener("nv:docs-hydrated", (ev) => {
          window.__NV_HYDRATED_DETAIL__ = ev.detail;
        });
      `,
    });
    await navCdp.send("Page.navigate", { url: `${origin}/` });
    await Promise.race([
      wasmHeld,
      new Promise((_, rej) => setTimeout(() => rej(new Error("Timed out holding WASM for pre-hydration nav test")), 8000)),
    ]);
    await navCdp.waitFor(
      `typeof document.__nvHost?.replay?.app === "function" && !!document.querySelector('[data-testid="landing-progress-cta"]')`,
      8000,
      "pre-hydration nav SSR DOM ready"
    );
    await navCdp.eval(`window.__nvPreHydrationSpaMarker = 99;`);

    // Click /progress CTA twice while its HTML fetch is paused: second click must NOT abort/re-fetch.
    await navCdp.eval(`document.querySelector('[data-testid="landing-progress-cta"]').click()`);
    await Promise.race([
      navHeld,
      new Promise((_, rej) => setTimeout(() => rej(new Error("Timed out intercepting pre-hydration /progress fetch")), 5000)),
    ]);
    const inFlightState = await navCdp.eval(`({
      hasNavPromise: !!document.__nvHost?.nav?.app,
      nvNavAttr: document.documentElement.dataset.nvNav,
      ariaBusy: document.getElementById("app").getAttribute("aria-busy"),
      marker: window.__nvPreHydrationSpaMarker,
      hydrated: !!window.__NV_DOCS__,
    })`);
    assert(inFlightState.hasNavPromise, "expected document.__nvHost.nav.app promise while fetch in-flight");
    assert(inFlightState.nvNavAttr === "1", `expected data-nv-nav="1", got ${inFlightState.nvNavAttr}`);
    assert(inFlightState.ariaBusy === "true", `expected aria-busy="true", got ${inFlightState.ariaBusy}`);
    assert(inFlightState.marker === 99, "pre-hydration click must not reload page");
    assert(!inFlightState.hydrated, "WASM must still be held");

    // Second click on same link must reuse the in-flight fetch (no second request).
    await navCdp.eval(`document.querySelector('[data-testid="landing-progress-cta"]').click()`);
    await new Promise((r) => setTimeout(r, 100));
    assert(navFetchCount === 1, `same-link double-click must not re-fetch (got ${navFetchCount})`);

    // Release WASM *while* /progress HTML fetch is still in-flight: bootstrap must await and reuse it!
    for (const requestId of heldWasm) {
      await navCdp.send("Fetch.continueRequest", { requestId });
    }
    await new Promise((r) => setTimeout(r, 150));
    for (const requestId of heldNav) {
      await navCdp.send("Fetch.continueRequest", { requestId });
    }
    await navCdp.send("Fetch.disable");

    await navCdp.waitFor(`!!window.__NV_HYDRATED_DETAIL__`, 12000, "hydration after reusing in-flight pre-hydration nav");
    const afterNav = await navCdp.eval(`({
      path: location.pathname,
      marker: window.__nvPreHydrationSpaMarker,
      mismatches: window.__NV_DOCS__.mismatches,
      adopted: window.__NV_DOCS__.adopted_nodes,
      navAttr: document.documentElement.dataset.nvNav ?? null,
      ariaBusy: document.getElementById("app").getAttribute("aria-busy"),
      hasNavPromise: !!document.__nvHost?.nav?.app,
    })`);
    assert(afterNav.path.includes("/progress"), `expected /progress route, got ${afterNav.path}`);
    assert(afterNav.marker === 99, `pre-hydration SPA nav caused full page reload! marker=${afterNav.marker}`);
    assert(afterNav.mismatches === 0, `expected 0 mismatches after pre-hydration SPA swap, got ${afterNav.mismatches}`);
    assert(afterNav.adopted > 0, `expected adopted_nodes > 0, got ${afterNav.adopted}`);
    assert(afterNav.navAttr === null && afterNav.ariaBusy === null && !afterNav.hasNavPromise, "nav pending state not cleaned up");
    assert(navCdp.consoleErrors.length === 0, `pre-hydration nav console errors: ${navCdp.consoleErrors.join(" | ")}`);
    assert(navCdp.pageErrors.length === 0, `pre-hydration nav page errors: ${navCdp.pageErrors.join(" | ")}`);
    navCdp.close();
    console.log(
      `    ✓ Pre-hydration <a href> JS-SPA nav preserved window marker (0 reloads), deduped same-link click, reused in-flight fetch on WASM handoff (adopted=${afterNav.adopted}, mismatches=0)`
    );
  }

  // 3e. Desktop (1440×900) /docs/reference/benchmarks screenshot + Post-hydration <a href> SPA Navigation
  const { cdp: deskBench } = await createPageCdp(debugPort);
  await deskBench.setViewport(1440, 900, false, 1);
  await deskBench.navigate(`${origin}/docs/reference/benchmarks/`);
  await deskBench.waitFor(`typeof window.__NV_HYDRATE_DOCS__ === "function"`, 8000, "desktop benchmarks islands shell ready");
  await deskBench.eval(`void window.__NV_HYDRATE_DOCS__()`);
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
  const { cdp: layoutCdp } = await createPageCdp(debugPort);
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
      await layoutCdp.waitFor(
        `typeof window.__NV_HYDRATE_DOCS__ === "function" || !!window.__NV_DOCS__`,
        8000,
        `${vw}x${vh} ${route} shell ready`
      );
      await layoutCdp.eval(`if (typeof window.__NV_HYDRATE_DOCS__ === "function") void window.__NV_HYDRATE_DOCS__()`);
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
}
