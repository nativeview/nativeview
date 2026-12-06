// Island trigger scenarios for the hydrated docs site (imported by run_docs_e2e.mjs). Every
// `<LiveDemo hydrate="…">` is an `IslandRegion`; the island controller must activate each one
// (`data-nv-hydrated="true"` + one `nv:island-hydrated` event) exactly when its trigger fires:
//   - interaction (`ui-playground`): not before, then on the first pointer press inside it;
//   - visible (`virtual-list-100k`, below the fold): not before, then once scrolled into view;
//   - idle (`router-sandbox`) and load (`crdt-simulator`): regions created by a client-side
//     navigation (no SSR markup, no page load) are stamped and activated too.

import { realClick } from "./pass2_e2e.mjs";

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
  await cdp.waitFor(`!!window.__NV_DOCS__ || !!window.__NV_DOCS_ERROR__`, 12000, "islands hydration");
  assert(!(await cdp.eval(`window.__NV_DOCS_ERROR__ || null`)), "islands: hydration error");

  const playground = await cdp.eval(regionExpr("ui-playground"));
  const list = await cdp.eval(regionExpr("virtual-list-100k"));
  assert(playground?.hydrate === "interaction", `ui-playground trigger: ${JSON.stringify(playground)}`);
  assert(list?.hydrate === "visible", `virtual-list-100k trigger: ${JSON.stringify(list)}`);
  assert(list.top > list.viewport + 200, `virtual-list-100k must start below the 200px margin: ${JSON.stringify(list)}`);

  // Past load and idle, neither region may have activated early.
  await new Promise((r) => setTimeout(r, 2500));
  for (const id of ["ui-playground", "virtual-list-100k"]) {
    assert(!(await cdp.eval(hydratedExpr(id))), `${id} activated before its trigger`);
  }
  assert((await cdp.eval(`window.__NV_ISLAND_EVENTS__.length`)) === 0, "no island event before any trigger");

  // visible: scrolled into view.
  await cdp.eval(`document.querySelector('[data-nv-island="virtual-list-100k"]').scrollIntoView({ block: "center" })`);
  await cdp.waitFor(hydratedExpr("virtual-list-100k"), 3000, "virtual-list-100k activates once visible");
  assert(!(await cdp.eval(hydratedExpr("ui-playground"))), "ui-playground must still wait for an interaction");

  // interaction: the first real pointer press inside the region.
  await realClick(cdp, '[data-testid="docs-demo-tab-preview-ui-playground"]');
  await cdp.waitFor(hydratedExpr("ui-playground"), 2000, "ui-playground activates on interaction");

  // Client-side navigations: regions the live renderer creates are stamped and activated.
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
    ["virtual-list-100k", "visible", "virtual-list-100k"],
    ["ui-playground", "interaction", "ui-playground"],
    ["router-sandbox", "idle", "router-sandbox"],
    ["crdt-simulator", "load", "crdt-simulator"],
  ];
  assert(JSON.stringify(events) === JSON.stringify(expected), `island events: ${JSON.stringify(events)}`);
  assert(cdp.consoleErrors.length === 0, `islands console errors: ${cdp.consoleErrors.join(" | ")}`);
  cdp.close();
  console.log("    ✓ interaction, visible, idle and load regions activate exactly at their trigger (SSR and SPA-created)");
}
