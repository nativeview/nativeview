import path from "node:path";
import { assert, COLLAPSED_JS, createPageCdp } from "./harness.mjs";

/**
 * Sections 1 & 2: JS-disabled static SSR verification on `/`, `/examples/`, `/docs/*`,
 * plus live desktop hydration, Hero tabs, theme toggle, Benchmark Explorer, `/progress`
 * treemap/drawer/matrix, `/benchmarks`, `/examples`, `/docs/guides/ui-components`,
 * and `⌘K` binary SearchIndex + CRDT simulator.
 */
export async function runSsrAndHydrationSuites({ debugPort, origin, shotsDir }) {
  // -----------------------------------------------------------------------
  // 1. JS-DISABLED STATIC SSR VERIFICATION (/, /examples/, /docs/, /docs/guides/ui-components/)
  // -----------------------------------------------------------------------
  console.log("==> [1/4] Verifying JS-disabled static SSR on /, /examples/, /docs/, and /docs/guides/ui-components/...");
  const { cdp: ssrCdp } = await createPageCdp(debugPort);
  await ssrCdp.setViewport(1440, 900, false, 1);
  await ssrCdp.send("Emulation.setScriptExecutionDisabled", { value: true });

  // 1a. Landing Page (/) & Examples Gallery (/examples/)
  for (const [route, expectedH1] of [
    ["/", "Real native views."],
    ["/examples/", "Examples"],
  ]) {
    const resp = await fetch(`${origin}${route}`);
    assert(resp.status === 200, `Expected HTTP 200 for ${route}, got ${resp.status}`);
    const rawHtml = await resp.text();
    assert(!rawHtml.includes("nativeview_web_shell"), `SSR ${route} must not reference web-shell bundles`);
    await ssrCdp.navigate(`${origin}${route}`);
    const info = await ssrCdp.eval(`(() => {
      const main = document.querySelector("main");
      const h1 = document.querySelector("h1");
      const root = document.querySelector('[data-testid="docs-root"]');
      const bg = root ? getComputedStyle(root).backgroundColor : getComputedStyle(document.body).backgroundColor;
      const sidebar = document.querySelector('[data-testid="docs-sidebar-desktop"]');
      return {
        hasMain: !!main,
        h1Text: h1 ? h1.textContent.trim() : "",
        proseLen: document.body.innerText.trim().length,
        bg,
        hasSidebar: !!sidebar,
        scrollOverflowX: document.documentElement.scrollWidth - window.innerWidth,
        hydrated: !!window.__NV_DOCS__,
      };
    })()`);
    assert(info.hasMain, `SSR ${route}: missing <main>`);
    assert(info.h1Text.includes(expectedH1), `SSR ${route}: expected H1 containing "${expectedH1}", got "${info.h1Text}"`);
    assert(info.proseLen > 300, `SSR ${route}: body prose too short (${info.proseLen})`);
    assert(info.bg === "rgb(9, 9, 11)", `SSR ${route}: expected #09090b bg, got ${info.bg}`);
    assert(!info.hasSidebar, `SSR ${route}: full-bleed page should not render docs sidebar`);
    assert(info.scrollOverflowX <= 2, `SSR ${route}: horizontal overflow (${info.scrollOverflowX}px)`);
    assert(!info.hydrated, `SSR ${route}: JS should be disabled`);
    console.log(`    ✓ SSR (JS off) ${route}: h1="${info.h1Text}", bg=${info.bg}, overflowX=${info.scrollOverflowX}px`);
  }

  // 1b. Docs Suite (/docs/, /docs/guides/ui-components/, /docs/guides/native-controls/)
  for (const route of ["/docs/", "/docs/guides/ui-components/", "/docs/guides/native-controls/"]) {
    const resp = await fetch(`${origin}${route}`);
    assert(resp.status === 200, `Expected HTTP 200 for ${route}, got ${resp.status}`);
    await ssrCdp.navigate(`${origin}${route}`);

    const info = await ssrCdp.eval(`(() => {
      const nav = document.querySelector("nav");
      const main = document.querySelector("main");
      const article = document.querySelector("article");
      const h1 = document.querySelector("h1");
      const code = document.querySelector("pre, code");
      const root = document.querySelector('[data-testid="docs-root"]');
      const bg = root ? getComputedStyle(root).backgroundColor : getComputedStyle(document.body).backgroundColor;
      const sidebar = document.querySelector('[data-testid="docs-sidebar-desktop"]');
      const toc = document.querySelector('[data-testid="docs-toc"]');
      return {
        hasNav: !!nav,
        hasMain: !!main,
        hasArticle: !!article,
        h1Text: h1 ? h1.textContent.trim() : "",
        hasCode: !!code,
        proseLen: document.body.innerText.trim().length,
        bg,
        sidebarW: sidebar ? sidebar.getBoundingClientRect().width : 0,
        mainW: main ? main.getBoundingClientRect().width : 0,
        tocW: toc ? toc.getBoundingClientRect().width : 0,
        hydrated: !!window.__NV_DOCS__,
        squeezed: ${COLLAPSED_JS}(document),
        docOverflowY: document.documentElement.scrollHeight - window.innerHeight,
        sidebarScrolls: (() => {
          const s = document.querySelector('[data-testid="docs-sidebar-scroll"]');
          return !!s && s.scrollHeight > s.clientHeight;
        })(),
      };
    })()`);
    assert(info.squeezed.length === 0, `SSR ${route}: elements squeezed below their content: ${info.squeezed.join(" | ")}`);
    assert(info.docOverflowY <= 1, `SSR ${route}: document vertical overflow ${info.docOverflowY}px (page scrolls besides the content pane)`);
    assert(info.sidebarScrolls, `SSR ${route}: desktop sidebar nav must overflow and scroll at 1440x900, not shrink to fit`);

    assert(info.hasNav, `SSR ${route}: missing <nav>`);
    assert(info.hasMain, `SSR ${route}: missing <main>`);
    assert(info.hasArticle, `SSR ${route}: missing <article>`);
    assert(info.h1Text.length > 0, `SSR ${route}: empty <h1>`);
    assert(info.hasCode, `SSR ${route}: missing code element`);
    assert(info.proseLen > 300, `SSR ${route}: prose too short (${info.proseLen})`);
    assert(info.bg === "rgb(9, 9, 11)", `SSR ${route}: expected #09090b bg, got ${info.bg}`);
    assert(info.sidebarW >= 240, `SSR ${route}: sidebar collapsed (${info.sidebarW}px)`);
    assert(info.mainW >= 500, `SSR ${route}: main column too narrow (${info.mainW}px)`);
    assert(info.tocW >= 200, `SSR ${route}: right TOC missing (${info.tocW}px)`);
    assert(!info.hydrated, `SSR ${route}: JS should be disabled`);
    console.log(
      `    ✓ SSR (JS off) ${route}: h1="${info.h1Text}", bg=${info.bg}, cols=${Math.round(info.sidebarW)}/${Math.round(info.mainW)}/${Math.round(info.tocW)}px`
    );
  }
  ssrCdp.close();

  // -----------------------------------------------------------------------
  // 2. JS-ENABLED HYDRATION ON LANDING (/), HERO TABS, THEME, ⌘K, DOCS & EXAMPLES GALLERY
  // -----------------------------------------------------------------------
  console.log("==> [2/4] Verifying Landing hydration, hero interactive tabs, theme toggle, ⌘K search, /docs/** & /examples/...");
  const { cdp } = await createPageCdp(debugPort);
  await cdp.setViewport(1440, 900, false, 1);

  const requestedUrls = [];
  cdp.ws.addEventListener("message", (ev) => {
    const msg = JSON.parse(typeof ev.data === "string" ? ev.data : ev.data.toString());
    if (msg.method === "Network.requestWillBeSent" && msg.params?.request?.url) {
      requestedUrls.push(msg.params.request.url);
    }
  });

  await cdp.send("Page.addScriptToEvaluateOnNewDocument", {
    source: `
      window.__SSR_CAPTURED_ROOT__ = null;
      window.__SSR_CAPTURED_H1__ = null;
      document.addEventListener("DOMContentLoaded", () => {
        window.__SSR_CAPTURED_ROOT__ = document.querySelector('#app [data-nv-id="1"]');
        window.__SSR_CAPTURED_H1__ = document.querySelector('#app h1');
      });
    `,
  });

  await cdp.navigate(`${origin}/`);
  await cdp.waitFor(`!!window.__NV_DOCS__ || !!window.__NV_DOCS_ERROR__`, 12000, "Landing WASM hydration");

  const hydrateInfo = await cdp.eval(`(() => {
    if (window.__NV_DOCS_ERROR__) return { error: window.__NV_DOCS_ERROR__ };
    const c = window.__NV_DOCS__;
    const rootAfter = document.querySelector('#app [data-nv-id="1"]');
    const h1After = document.querySelector('#app h1');
    return {
      hydrated: c.hydrated,
      adopted: c.adopted_nodes,
      mismatches: c.mismatches,
      replaced: c.replaced_nodes,
      seededRules: c.seeded_rules,
      route: c.current_route,
      darkMode: c.dark_mode,
      rootIdentityPreserved: window.__SSR_CAPTURED_ROOT__ !== null && window.__SSR_CAPTURED_ROOT__ === rootAfter,
      h1IdentityPreserved: window.__SSR_CAPTURED_H1__ !== null && window.__SSR_CAPTURED_H1__ === h1After,
    };
  })()`);

  assert(!hydrateInfo.error, `WASM hydration error: ${hydrateInfo.error}`);
  assert(hydrateInfo.hydrated === true, "expected hydrated=true");
  assert(hydrateInfo.adopted > 50, `expected adopted > 50, got ${hydrateInfo.adopted}`);
  assert(hydrateInfo.mismatches === 0, `expected 0 hydration mismatches on /, got ${hydrateInfo.mismatches}`);
  assert(hydrateInfo.replaced === 0, `expected 0 replaced nodes on /, got ${hydrateInfo.replaced}`);
  assert(hydrateInfo.rootIdentityPreserved, "Landing SSR root DOM identity was NOT preserved!");
  assert(hydrateInfo.h1IdentityPreserved, "Landing SSR <h1> DOM identity was NOT preserved!");
  assert(
    !requestedUrls.some((u) => u.includes("nativeview_web_shell")),
    `Landing page must never request web-shell bundles! Requests: ${requestedUrls.join(", ")}`
  );
  console.log(
    `    ✓ Landing hydrated in-place: adopted=${hydrateInfo.adopted}, mismatches=0, domIdentityPreserved=true`
  );

  // Screenshot 1: Landing Desktop Dark (1440x900)
  await cdp.capturePng(path.join(shotsDir, "landing-desktop-dark.png"));

  // Interactive Hero Preview Card checks (Spring preset + impulse -> Rust code tab -> Live UI)
  await cdp.eval(`document.querySelector('[data-testid="hero-preset-bouncy"]').click()`);
  await cdp.waitFor(
    `document.querySelector('[data-testid="hero-readout"]')?.textContent?.includes("Bouncy")`,
    4000,
    "hero spring preset Bouncy"
  );
  await cdp.eval(`document.querySelector('[data-testid="hero-impulse"]').click()`);
  await cdp.eval(`document.querySelector('[data-testid="hero-tab-code"]').click()`);
  await cdp.waitFor(`!!document.querySelector('[data-testid="hero-panel-code"]')`, 4000, "hero Rust code tab");
  await cdp.eval(`document.querySelector('[data-testid="hero-tab-live"]').click()`);
  await cdp.waitFor(`!!document.querySelector('[data-testid="hero-panel-live"]')`, 4000, "hero Live UI restore");
  console.log("    ✓ Hero Preview Card tabs (Live Spring -> Rust Code -> Live UI) verified");

  // Theme toggle Dark -> Light -> Screenshot 2 -> Dark (via desktop Workbench popover)
  await cdp.eval(`document.querySelector('[data-testid="docs-workbench-toggle"]').click()`);
  await cdp.waitFor(`!!document.querySelector('[data-testid="docs-theme-mode-option-light"]')`, 4000, "workbench open for light theme");
  await cdp.eval(`document.querySelector('[data-testid="docs-theme-mode-option-light"]').click()`);
  await cdp.waitFor(`window.__NV_DOCS__.dark_mode === false`, 4000, "light theme switch");
  await cdp.eval(`document.querySelector('[data-testid="docs-workbench-toggle"]').click()`);
  await cdp.waitFor(`!document.querySelector('[data-testid="docs-theme-mode"]')`, 4000, "workbench close before light screenshot");
  const lightBg = await cdp.eval(`getComputedStyle(document.querySelector('[data-testid="docs-root"]')).backgroundColor`);
  // `Theme::preset(Polarity::Light, Skin::Precision).with_tenant(TenantBrand::DOCS).surface.canvas` (#f6f6f8).
  assert(lightBg === "rgb(246, 246, 248)", `Expected light canvas rgb(246, 246, 248), got ${lightBg}`);
  await cdp.capturePng(path.join(shotsDir, "landing-desktop-light.png"));
  console.log(`    ✓ Landing light mode verified (landing-desktop-light.png captured)`);

  await cdp.eval(`document.querySelector('[data-testid="docs-workbench-toggle"]').click()`);
  await cdp.waitFor(`!!document.querySelector('[data-testid="docs-theme-mode-option-system"]')`, 4000, "workbench open for system theme");
  await cdp.eval(`document.querySelector('[data-testid="docs-theme-mode-option-system"]').click()`);
  await cdp.waitFor(`window.__NV_DOCS__.dark_mode === true`, 4000, "dark theme restore");
  await cdp.eval(`document.querySelector('[data-testid="docs-workbench-toggle"]').click()`);
  await cdp.waitFor(`!document.querySelector('[data-testid="docs-theme-mode"]')`, 4000, "workbench close after dark restore");

  // Live Progress Teaser & L4 nativeview-charts Benchmark Explorer on `/`: verify SVG charts, Log10/Linear switch, category filter & Table view
  await cdp.eval(`document.querySelector('[data-testid="bench-controls-bar"]').scrollIntoView({ block: "start" })`);
  await new Promise((r) => setTimeout(r, 200));
  await cdp.waitFor(
    `!!document.querySelector('[data-testid="bench-latest-chart"] svg') && !!document.querySelector('[data-testid="landing-maturity-chart"] svg')`,
    4000,
    "benchmark and maturity nativeview-charts SVGs"
  );
  await cdp.capturePng(path.join(shotsDir, "landing-benchmarks.png"));

  await cdp.waitFor(
    `document.querySelector('[data-testid="bench-scale-badge"]')?.textContent?.includes("Log10")`,
    4000,
    "initial Log10 scale badge"
  );
  await cdp.eval(`document.querySelector('[data-testid="bench-log-scale"]').click()`);
  await cdp.waitFor(
    `document.querySelector('[data-testid="bench-scale-badge"]')?.textContent?.includes("Linear")`,
    4000,
    "benchmark Linear scale toggle"
  );
  await cdp.eval(`document.querySelector('[data-testid="bench-log-scale"]').click()`);
  await cdp.waitFor(
    `document.querySelector('[data-testid="bench-scale-badge"]')?.textContent?.includes("Log10")`,
    4000,
    "benchmark Log10 scale restore"
  );
  await cdp.eval(`document.querySelector('[data-testid="bench-filter-cxx-scene"]').click()`);
  await cdp.waitFor(
    `document.querySelector('[data-testid="bench-bar-legend"]')?.textContent?.includes("cxx:") || document.querySelector('[data-testid="bench-bar-legend"]')?.textContent?.includes("scene_read")`,
    4000,
    "benchmark C++ SceneReader category filter"
  );
  await cdp.eval(`document.querySelector('[data-testid="bench-filter-all"]').click()`);
  await cdp.waitFor(
    `document.querySelector('[data-testid="bench-bar-legend"]')?.textContent?.includes("get_iface")`,
    4000,
    "benchmark All filter restore"
  );
  await cdp.eval(`document.querySelector('[data-testid="bench-table-toggle"]').click()`);
  await cdp.waitFor(
    `!!document.querySelector('[data-testid="bench-latest-table"]') && !document.querySelector('[data-testid="bench-latest-chart"]')`,
    4000,
    "benchmark Table view toggle"
  );
  await cdp.eval(`document.querySelector('[data-testid="bench-table-toggle"]').click()`);
  await cdp.waitFor(
    `!!document.querySelector('[data-testid="bench-latest-chart"] svg')`,
    4000,
    "benchmark Chart view restore"
  );
  console.log("    ✓ Landing Live Progress teaser & nativeview-charts Benchmark Explorer (Log10/Linear, filters, Table view, landing-benchmarks.png) verified");

  // SPA navigation from Landing -> /progress (treemap weighting/area/drawer + 30-module search)
  await cdp.eval(`window.__SPA_ALIVE__ = "yes";`);
  await cdp.eval(`document.querySelector('[data-testid="landing-progress-cta"]').click()`);
  await cdp.waitFor(`location.pathname.endsWith("/progress") && !!document.querySelector('[data-testid="progress-page"]')`, 5000, "SPA pushState to /progress");
  assert((await cdp.eval(`window.__SPA_ALIVE__`)) === "yes", "Progress nav reloaded the page!");
  await cdp.waitFor(
    `!!document.querySelector('[data-testid="progress-treemap-chart"] svg') && !!document.querySelector('[data-testid="progress-maturity-trend-chart"] svg')`,
    4000,
    "/progress nativeview-charts SVGs"
  );
  await cdp.eval(`document.querySelector('[data-testid="treemap-weight-equal"]').click()`);
  await cdp.waitFor(`document.querySelector('[data-testid="treemap-weight-equal"]')?.getAttribute("aria-pressed") === "true"`, 4000, "treemap Equal weight toggle");
  await cdp.eval(`document.querySelector('[data-testid="treemap-area-modules"]').click()`);
  assert(
    !(await cdp.eval(`!!document.querySelector('[data-testid="treemap-pkg-chips"]')`)),
    "treemap package chips must not exist"
  );
  await cdp.waitFor(
    `!!Array.from(document.querySelectorAll('[data-testid="progress-treemap-chart"] svg .nv-ch-tile[role="button"]')).find(t => t.getAttribute("aria-label")?.startsWith("camera —"))`,
    4000,
    "clickable camera tile in treemap SVG"
  );
  await cdp.eval(`(() => {
    const tile = Array.from(document.querySelectorAll('[data-testid="progress-treemap-chart"] svg .nv-ch-tile[role="button"]'))
      .find(t => t.getAttribute("aria-label")?.startsWith("camera —"));
    tile.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
  })()`);
  await cdp.waitFor(
    `document.querySelector('[data-testid="treemap-detail-drawer"]')?.textContent?.includes("modules/camera")`,
    4000,
    "treemap detail drawer after tile click"
  );
  assert(
    await cdp.eval(`(() => {
      const tile = Array.from(document.querySelectorAll('[data-testid="progress-treemap-chart"] svg .nv-ch-tile[role="button"]'))
        .find(t => t.getAttribute("aria-label")?.startsWith("camera —"));
      return tile?.getAttribute("data-selected") === "true" && tile?.getAttribute("aria-pressed") === "true";
    })()`),
    "clicked treemap tile must be marked selected and aria-pressed=true"
  );
  // Keyboard Enter activation on another tile updates drawer and preserves focus on the tile
  await cdp.eval(`(() => {
    const tile = Array.from(document.querySelectorAll('[data-testid="progress-treemap-chart"] svg .nv-ch-tile[role="button"]'))
      .find(t => t.getAttribute("aria-label")?.startsWith("charts —"));
    tile.focus();
    tile.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
  })()`);
  await cdp.waitFor(
    `document.querySelector('[data-testid="treemap-detail-drawer"]')?.textContent?.includes("modules/charts")`,
    4000,
    "treemap detail drawer after keyboard Enter on tile"
  );
  assert(
    await cdp.eval(`document.activeElement?.getAttribute("aria-label")?.startsWith("charts —")`),
    "keyboard activation on treemap tile must preserve focus on the tile"
  );
  // Shift+Space is ignored (must neither preventDefault nor change selection); plain Space activates without scrolling
  const shiftCheck = await cdp.eval(`(() => {
    const tile = Array.from(document.querySelectorAll('[data-testid="progress-treemap-chart"] svg .nv-ch-tile[role="button"]'))
      .find(t => t.getAttribute("aria-label")?.startsWith("camera —"));
    tile.focus();
    const shiftEv = new KeyboardEvent("keydown", { key: " ", shiftKey: true, bubbles: true, cancelable: true });
    tile.dispatchEvent(shiftEv);
    return {
      shiftIgnored: !shiftEv.defaultPrevented,
      stillCharts: !!document.querySelector('[data-testid="treemap-detail-drawer"]')?.textContent?.includes("modules/charts"),
    };
  })()`);
  assert(shiftCheck.shiftIgnored && shiftCheck.stillCharts, `Shift+Space handling mismatch: ${JSON.stringify(shiftCheck)}`);
  const spacePrevented = await cdp.eval(`(() => {
    const tile = Array.from(document.querySelectorAll('[data-testid="progress-treemap-chart"] svg .nv-ch-tile[role="button"]'))
      .find(t => t.getAttribute("aria-label")?.startsWith("camera —"));
    const spaceEv = new KeyboardEvent("keydown", { key: " ", bubbles: true, cancelable: true });
    tile.dispatchEvent(spaceEv);
    return spaceEv.defaultPrevented;
  })()`);
  assert(spacePrevented, "plain Space on treemap tile must preventDefault to avoid page scroll");
  await cdp.waitFor(
    `document.querySelector('[data-testid="treemap-detail-drawer"]')?.textContent?.includes("modules/camera")`,
    4000,
    "treemap detail drawer after Space key on tile"
  );
  await cdp.eval(`(() => {
    const inp = document.querySelector('[data-testid="module-matrix-search"]');
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
    setter.call(inp, "android");
    inp.dispatchEvent(new Event("input", { bubbles: true }));
  })()`);
  await cdp.waitFor(
    `!!document.querySelector('[data-testid="module-row-camera"]') && !document.querySelector('[data-testid="module-row-island"]')`,
    4000,
    "module matrix leaf search"
  );
  console.log("    ✓ SPA /progress dashboard (treemap weighting/filter/drawer + 30-module matrix search) verified");

  // SPA navigation from /progress -> /benchmarks (charts, WASM gauge, table search & Ops/s sort)
  await cdp.eval(`document.querySelector('[data-testid="progress-to-benchmarks-link"]').click()`);
  await cdp.waitFor(`location.pathname.endsWith("/benchmarks") && !!document.querySelector('[data-testid="benchmarks-page"]')`, 5000, "SPA pushState to /benchmarks");
  assert((await cdp.eval(`window.__SPA_ALIVE__`)) === "yes", "Benchmarks nav reloaded the page!");
  await cdp.waitFor(
    `!!document.querySelector('[data-testid="bench-latest-chart"] svg') && !!document.querySelector('[data-testid="bench-wasm-gauge"]')`,
    4000,
    "/benchmarks SVG chart and WASM gauge"
  );
  await cdp.eval(`document.querySelector('[data-testid="bench-sort-ops"] button').click()`);
  await cdp.waitFor(`document.querySelector('[data-testid="bench-sort-ops"]')?.getAttribute("aria-sort") === "descending"`, 4000, "benchmarks Ops/s descending sort");
  await cdp.eval(`document.querySelector('[data-testid="bench-sort-ops"] button').click()`);
  await cdp.waitFor(`document.querySelector('[data-testid="bench-sort-ops"]')?.getAttribute("aria-sort") === "ascending"`, 4000, "benchmarks Ops/s ascending sort");
  await cdp.eval(`(() => {
    const inp = document.querySelector('[data-testid="bench-table-search"]');
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
    setter.call(inp, "scene_read");
    inp.dispatchEvent(new Event("input", { bubbles: true }));
  })()`);
  await cdp.waitFor(
    `!!document.querySelector('[data-testid="bench-row-cxx::scene_read_all_1000"]') && !document.querySelector('[data-testid="bench-row-rust::abi/nv_get_interface/lookup_interface"]')`,
    4000,
    "benchmarks table search filter"
  );
  console.log("    ✓ SPA /benchmarks dashboard (nativeview-charts SVG, WASM gauge, Ops/s sort & search) verified");

  // SPA navigation from /benchmarks -> Examples Gallery (/examples)
  await cdp.eval(`document.querySelector('[data-testid="docs-section-examples"]').click()`);
  await cdp.waitFor(`location.pathname.endsWith("/examples")`, 5000, "SPA pushState to /examples");
  assert((await cdp.eval(`window.__SPA_ALIVE__`)) === "yes", "Examples nav reloaded the page!");
  await cdp.waitFor(`!!document.querySelector('[data-testid="examples-gallery-page"]')`, 4000, "examples gallery mount");
  await cdp.capturePng(path.join(shotsDir, "examples-gallery.png"));
  console.log("    ✓ SPA navigation to /examples verified (examples-gallery.png captured)");

  // Switch live embedded playgrounds on /examples (CRDT + 100k VirtualList)
  await cdp.eval(`document.querySelector('[data-testid="examples-pg-tab-crdt-simulator"]').click()`);
  await cdp.waitFor(`!!document.querySelector('[data-testid="pg-crdt-convergence"]')`, 4000, "gallery CRDT tab");
  await cdp.eval(`document.querySelector('[data-testid="examples-pg-tab-virtual-list-100k"]').click()`);
  await cdp.waitFor(`!!document.querySelector('[data-testid="pg-vlist-jump-75000"]')`, 4000, "gallery 100k VirtualList tab");
  await cdp.eval(`document.querySelector('[data-testid="pg-vlist-jump-75000"]').click()`);
  await cdp.waitFor(
    `document.querySelector('[data-testid="pg-vlist-selected"]')?.textContent?.includes("#75000")`,
    4000,
    "VirtualList jump to #75000"
  );
  console.log("    ✓ /examples embedded CRDT & 100k VirtualList playgrounds verified");

  // SPA navigation from Examples -> Docs (/docs) -> /docs/guides/ui-components
  await cdp.eval(`document.querySelector('[data-testid="docs-section-docs"]').click()`);
  await cdp.waitFor(`location.pathname.endsWith("/docs")`, 5000, "SPA pushState to /docs");
  assert((await cdp.eval(`window.__SPA_ALIVE__`)) === "yes", "Docs nav reloaded the page!");
  await cdp.eval(`document.querySelector('[data-testid="docs-nav-guides-ui-components"]').click()`);
  await cdp.waitFor(
    `location.pathname.endsWith("/docs/guides/ui-components") && !!document.querySelector('[data-testid="pg-ui-root"]')`,
    5000,
    "SPA sidebar nav to /docs/guides/ui-components"
  );
  await cdp.eval(`document.querySelector('[data-testid="pg-ui-save"]').click()`);
  await cdp.waitFor(
    `!!document.querySelector('[data-testid="pg-ui-toast-viewport"]')`,
    4000,
    "UI playground save toast"
  );
  await cdp.eval(`document.querySelector('[data-testid="pg-ui-delete"]').click()`);
  await cdp.waitFor(
    `!!document.querySelector('[data-testid="pg-ui-confirm-dialog"]')`,
    4000,
    "UI playground delete confirmation dialog"
  );
  await cdp.eval(`document.querySelector('[data-testid="pg-ui-confirm-cancel"]').click()`);
  await cdp.waitFor(
    `!document.querySelector('[data-testid="pg-ui-confirm-dialog"]')`,
    4000,
    "UI playground delete dialog cancel"
  );
  console.log("    ✓ Docs /docs/guides/ui-components + UI Playground verified");

  // ⌘K Search Modal + real binary SearchIndex query -> /docs/guides/local-first-crdt
  await cdp.eval(`window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", metaKey: true, bubbles: true, cancelable: true }))`);
  await cdp.waitFor(`!!document.querySelector('[data-testid="docs-search-dialog"]')`, 4000, "⌘K search modal open");
  await cdp.eval(`(() => {
    const inp = document.querySelector('[data-testid="docs-search-input"]');
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
    setter.call(inp, "CRDT");
    inp.dispatchEvent(new Event("input", { bubbles: true }));
  })()`);
  await cdp.waitFor(
    `document.querySelector('[data-testid="docs-search-hit-0"]')?.textContent?.toLowerCase()?.includes("crdt")`,
    4000,
    "SearchIndex filtering for CRDT"
  );
  await cdp.eval(`document.querySelector('[data-testid="docs-search-hit-0"]').click()`);
  await cdp.waitFor(
    `location.pathname.endsWith("/docs/guides/local-first-crdt") && !document.querySelector('[data-testid="docs-search-dialog"]')`,
    5000,
    "search hit navigation to /docs/guides/local-first-crdt"
  );
  assert((await cdp.eval(`window.__SPA_ALIVE__`)) === "yes", "Search navigation reloaded the page!");

  await cdp.eval(`document.querySelector('[data-testid="pg-crdt-a-edit"]').click()`);
  await cdp.eval(`document.querySelector('[data-testid="pg-crdt-b-edit"]').click()`);
  await cdp.eval(`document.querySelector('[data-testid="pg-crdt-sync"]').click()`);
  await cdp.waitFor(
    `document.querySelector('[data-testid="pg-crdt-convergence"]')?.textContent?.includes("Converged") && !document.querySelector('[data-testid="pg-crdt-bytes"]')?.textContent?.includes("0 B")`,
    4000,
    "CRDT simulator NvCrdtDelta sync"
  );
  console.log("    ✓ ⌘K SearchIndex + CRDT binary NvCrdtDelta convergence passed with 0 reloads");

  assert(cdp.consoleErrors.length === 0, `Desktop console errors: ${cdp.consoleErrors.join(" | ")}`);
  assert(cdp.pageErrors.length === 0, `Desktop page errors: ${cdp.pageErrors.join(" | ")}`);
  cdp.close();
}
