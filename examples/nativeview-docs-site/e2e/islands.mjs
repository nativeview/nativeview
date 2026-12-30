// Island trigger scenarios for the hydrated docs site (imported by run.mjs). Every
// `<LiveDemo hydrate="…">` is an `IslandRegion`; the island controller must activate each one
// (`data-nv-hydrated="true"` + one `nv:island-hydrated` event) exactly when its trigger fires:
//   - interaction (`ui-components`): not before, then on the first pointer press inside it;
//   - visible (`canvas-draw1`): activates once visible;
//   - idle (`router-sandbox`) and load (`crdt-simulator`): regions created by a client-side
//     navigation (no SSR markup, no page load) are stamped and activated too.

import { realClick } from "./pass2.mjs";

const RECORD_EVENTS = `
  window.__NV_ISLAND_EVENTS__ = [];
  document.addEventListener("nv:island-hydrated", (e) => {
    window.__NV_ISLAND_EVENTS__.push({
      id: e.detail.islandId,
      trigger: e.detail.trigger,
      attr: e.target.getAttribute("data-nv-island"),
      at: performance.now(),
    });
  }, true);
`;

const regionExpr = (id) => `(() => {
  const el = document.querySelector('[data-nv-island="${id}"]');
  return el && {
    hydrate: el.getAttribute("data-nv-hydrate"),
    hydrated: el.getAttribute("data-nv-hydrated") === "true",
    top: Math.round(el.getBoundingClientRect().top),
    viewport: innerHeight,
  };
})()`;

const hydratedExpr = (id) => `document.querySelector('[data-nv-island="${id}"]')?.getAttribute("data-nv-hydrated") === "true"`;

export async function runIslandScenarios({ createPageCdp, debugPort, origin, assert }) {
  console.log("==> Islands: every LiveDemo trigger activates its region at the right moment");
  const { cdp } = await createPageCdp(debugPort);
  await cdp.setViewport(1440, 900, false, 1);
  await cdp.send("Page.addScriptToEvaluateOnNewDocument", { source: RECORD_EVENTS });
  await cdp.navigate(`${origin}/docs/guides/ui-components/`);
  await cdp.waitFor(
    `typeof window.__NV_HYDRATE_DOCS__ === "function" && !!document.querySelector('[data-nv-island="ui-components"]')`,
    8000,
    "islands SSR + bootstrap ready"
  );
  assert(!(await cdp.eval(`!!window.__NV_DOCS__`)), "ui-components page must stay zero-WASM before interaction");

  const playground = await cdp.eval(regionExpr("ui-components"));
  assert(playground?.hydrate === "interaction", `ui-components trigger: ${JSON.stringify(playground)}`);

  // Past load and idle, the interaction region must not have activated early.
  await new Promise((r) => setTimeout(r, 2500));
  assert(!(await cdp.eval(hydratedExpr("ui-components"))), "ui-components activated before its trigger");
  assert(!(await cdp.eval(`!!window.__NV_DOCS__`)), "WASM hydrated before interaction trigger");
  assert((await cdp.eval(`window.__NV_ISLAND_EVENTS__.length`)) === 0, "no island event before any trigger");

  // interaction: the first real pointer press inside the region wakes both the island and docs WASM.
  await realClick(cdp, '[data-testid="docs-demo-tab-preview-ui-components"]');
  await cdp.waitFor(hydratedExpr("ui-components"), 2000, "ui-components activates on interaction");
  await cdp.waitFor(`!!window.__NV_DOCS__ || !!window.__NV_DOCS_ERROR__`, 12000, "islands on-demand hydration");
  assert(!(await cdp.eval(`window.__NV_DOCS_ERROR__ || null`)), "islands: hydration error");
  const hydReport = await cdp.eval(`({ m: window.__NV_DOCS__.mismatches, r: window.__NV_DOCS__.replaced_nodes })`);
  assert(hydReport.m === 0 && hydReport.r === 0, `islands hydration drift: ${JSON.stringify(hydReport)}`);

  // Client-side navigations: regions the live renderer creates are stamped and activated.
  await realClick(cdp, '[data-testid="docs-nav-guides-canvas-draw1"]');
  await cdp.waitFor(`/\\/guides\\/canvas-draw1\\/?$/.test(location.pathname)`, 4000, "SPA navigation to canvas-draw1");
  await cdp.waitFor(`!!document.querySelector('[data-nv-island="canvas-draw1"]')`, 4000, "canvas-draw1 region rendered");
  assert((await cdp.eval(regionExpr("canvas-draw1"))).hydrate === "visible", "canvas-draw1 trigger stamped live");
  await cdp.eval(`document.querySelector('[data-nv-island="canvas-draw1"]').scrollIntoView({ block: "center" })`);
  await cdp.waitFor(hydratedExpr("canvas-draw1"), 3000, "canvas-draw1 activates once visible");

  await realClick(cdp, '[data-testid="docs-nav-guides-routing"]');
  await cdp.waitFor(`/\\/guides\\/routing\\/?$/.test(location.pathname)`, 4000, "SPA navigation to routing");
  await cdp.waitFor(`!!document.querySelector('[data-nv-island="router-sandbox"]')`, 4000, "router-sandbox region rendered");
  assert((await cdp.eval(regionExpr("router-sandbox"))).hydrate === "idle", "router-sandbox trigger stamped live");
  await cdp.waitFor(hydratedExpr("router-sandbox"), 4000, "router-sandbox activates when idle");

  await realClick(cdp, '[data-testid="docs-nav-guides-local-first-crdt"]');
  await cdp.waitFor(`/\\/guides\\/local-first-crdt\\/?$/.test(location.pathname)`, 4000, "SPA navigation to local-first-crdt");
  await cdp.waitFor(`!!document.querySelector('[data-nv-island="crdt-simulator"]')`, 4000, "crdt-simulator region rendered");
  assert((await cdp.eval(regionExpr("crdt-simulator"))).hydrate === "load", "crdt-simulator trigger stamped live");
  await cdp.waitFor(hydratedExpr("crdt-simulator"), 500, "crdt-simulator activates on load");

  const events = await cdp.eval(`window.__NV_ISLAND_EVENTS__.map(({ id, trigger, attr }) => [id, trigger, attr])`);
  const expected = [
    ["ui-components", "interaction", "ui-components"],
    ["canvas-draw1", "visible", "canvas-draw1"],
    ["router-sandbox", "idle", "router-sandbox"],
    ["crdt-simulator", "load", "crdt-simulator"],
  ];
  assert(JSON.stringify(events) === JSON.stringify(expected), `island events: ${JSON.stringify(events)}`);
  assert(cdp.consoleErrors.length === 0, `islands console errors: ${cdp.consoleErrors.join(" | ")}`);
  cdp.close();
  console.log("    ✓ interaction, visible, idle and load regions activate exactly at their trigger (SSR and SPA-created)");
}
