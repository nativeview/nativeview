// Fast iteration: `NV_E2E_ONLY=<name>` builds only the suite's `bundle` and runs only that suite
// on `url` (about a minute instead of the full multi-app run). `ready` is evaluated in the page;
// `run(ctx)` gets the runner's `{ cdp, evalJs, waitForCondition, clickElement, pressKey,
// capturePng, qaDir }` context.

import { runCameraWebSuite } from "./platform/camera.mjs";
import { runCanvasLiveDprSuite } from "./graphics/canvas_dpr.mjs";
import { runCanvasParitySuite } from "./graphics/canvas_parity.mjs";
import { runChartsParitySuite } from "./graphics/charts_parity.mjs";
import { runClipboardWebSuite } from "./platform/clipboard.mjs";
import { runCloseRequestFallbackSuite, runCloseRequestSuite } from "./kitchen_sink/close_request.mjs";
import { runHostConformanceWebSuite, runPackConformanceWebSuite } from "./conformance.mjs";
import { runContextMenuScrubSuite } from "./kitchen_sink/context_menu_scrub.mjs";
import { runCollectionSuite } from "./kitchen_sink/collection.mjs";
import { runContainerQuerySuite } from "./kitchen_sink/container_query.mjs";
import { runDockSuite } from "./kitchen_sink/dock.mjs";
import { runGridScrollSuite } from "./kitchen_sink/grid_scroll.mjs";
import { runLayoutAndDndSection, runLayoutObserverCheck } from "./kitchen_sink/layout_dnd.mjs";
import { runCoreControlsSuite } from "./controls/core.mjs";
import { runFilesystemWebSuite } from "./platform/filesystem.mjs";
import { runGesturesWebSuite } from "./platform/gestures.mjs";
import { runForcedColorsBehavioralSuite } from "./kitchen_sink/forced_colors.mjs";
import { runKitchenSinkBehavioralSuite, setViewport } from "./kitchen_sink/behavioral.mjs";
import { runOverlaysSection } from "./kitchen_sink/overlays.mjs";
import { runLinkingWebSuite } from "./platform/linking.mjs";
import { runNativeComponentWebSuite } from "./platform/native_component.mjs";
import { runNativeControlsSuite } from "./controls/native.mjs";
import { runSoftKeyboardSuite } from "./kitchen_sink/soft_keyboard.mjs";
import { runStudioStoragePersistenceSuite } from "./studio/views.mjs";
import { runTvGamepadE2eSuite } from "./platform/tv_gamepad.mjs";
import { runTvLiveProbesSuite } from "./platform/tv_probes.mjs";
import { runStyleCostCheck } from "./kitchen_sink/style_cost.mjs";
import { runVectorSectionSuite } from "./graphics/vector_section.mjs";

const KITCHEN_SINK_READY = () => window.__nvController?.app_name === "KitchenSinkApp";
const STUDIO_DEV_READY = () =>
  window.__nvBundle === "dev" && window.__nvController?.app_name === "StudioWorkspaceApp";

const KITCHEN_SINK = { bundle: "kitchen-sink", url: "?app=kitchen-sink&ws=off&reset=1", ready: KITCHEN_SINK_READY };

const navigate = (ctx, testId, label) =>
  ctx.clickElement(ctx.cdp, `document.querySelector('#app [data-testid="${testId}"]')`, label);

const ONLY_SUITES = {
  "kitchen-sink": { ...KITCHEN_SINK, bundles: ["kitchen-sink", "dev"], run: (ctx) => runKitchenSinkBehavioralSuite(ctx) },
  overlays: {
    ...KITCHEN_SINK,
    async run(ctx) {
      await setViewport(ctx.cdp, 1280, 840, false);
      await runOverlaysSection({ ...ctx, qaDir: process.env.NV_KS_QA_DIR || ctx.qaDir });
    },
  },
  dock: {
    ...KITCHEN_SINK,
    run: (ctx) => runDockSuite({ ...ctx, qaDir: process.env.NV_KS_QA_DIR || ctx.qaDir }),
  },
  "context-menu-scrub": {
    ...KITCHEN_SINK,
    run: (ctx) => runContextMenuScrubSuite({ ...ctx, qaDir: process.env.NV_KS_QA_DIR || ctx.qaDir }),
  },
  "native-controls": {
    ...KITCHEN_SINK,
    async run(ctx) {
      await setViewport(ctx.cdp, 1280, 840, false);
      await navigate(ctx, "ks-nav-forms", "Navigate to Forms");
      await runNativeControlsSuite({ ...ctx, setViewport });
    },
  },
  "core-controls": {
    ...KITCHEN_SINK,
    async run(ctx) {
      await navigate(ctx, "ks-nav-forms", "Navigate to Forms");
      await runCoreControlsSuite(ctx);
      for (const [w, h, mobile, name] of [[1280, 840, false, "desktop"], [390, 844, true, "mobile"]]) {
        await setViewport(ctx.cdp, w, h, mobile);
        await ctx.evalJs(ctx.cdp, `document.querySelector('[data-testid="ks-core-controls-card"]').scrollIntoView({ block: 'start' })`);
        await ctx.capturePng(ctx.cdp, ctx.qaDir, `core-controls-${name}`);
      }
    },
  },
  "soft-keyboard": { ...KITCHEN_SINK, run: (ctx) => runSoftKeyboardSuite(ctx) },
  "forced-colors": { ...KITCHEN_SINK, run: (ctx) => runForcedColorsBehavioralSuite(ctx) },
  vector: {
    ...KITCHEN_SINK,
    async run(ctx) {
      await runVectorSectionSuite(ctx);
      await setViewport(ctx.cdp, 390, 844, true);
      await ctx.evalJs(ctx.cdp, `document.querySelector('[data-testid="section-vector"]').scrollIntoView({ block: 'start' })`);
      await ctx.capturePng(ctx.cdp, ctx.qaDir, "mobile-07-vector");
    },
  },
  "close-requests": {
    ...KITCHEN_SINK,
    async run(ctx) {
      await navigate(ctx, "ks-nav-overlays", "Navigate to Overlays");
      await runCloseRequestSuite(ctx);
      await runCloseRequestFallbackSuite({ ...ctx, url: KITCHEN_SINK.url });
    },
  },
  "container-queries": {
    ...KITCHEN_SINK,
    async run(ctx) {
      await navigate(ctx, "ks-nav-layout", "Navigate to Layout");
      await runContainerQuerySuite(ctx);
    },
  },
  virtualization: {
    ...KITCHEN_SINK,
    async run(ctx) {
      await setViewport(ctx.cdp, 1280, 840, false);
      await runLayoutAndDndSection(ctx);
    },
  },
  collection: {
    ...KITCHEN_SINK,
    async run(ctx) {
      await setViewport(ctx.cdp, 1280, 840, false);
      await navigate(ctx, "ks-nav-layout", "Navigate to Layout");
      await runCollectionSuite({ ...ctx, qaDir: process.env.NV_KS_QA_DIR || ctx.qaDir });
    },
  },
  "style-cost": {
    ...KITCHEN_SINK,
    async run(ctx) {
      await setViewport(ctx.cdp, 1280, 840, false);
      await navigate(ctx, "ks-nav-layout", "Navigate to Layout");
      await ctx.waitForCondition(ctx.cdp, "The demos of the lists", () => Boolean(document.querySelector('[data-testid="ks-vl-demo-sheet"]')));
      await ctx.clickElement(ctx.cdp, `document.querySelector('[data-testid="ks-vl-demo-sheet"]')`, "Switch to the sheet");
      await ctx.waitForCondition(ctx.cdp, "The sheet", () => Boolean(document.querySelector('[data-testid="ks-sheet-cell-3-1"]')));
      await runStyleCostCheck(ctx);
    },
  },
  "grid-scroll": {
    ...KITCHEN_SINK,
    async run(ctx) {
      await setViewport(ctx.cdp, 1280, 840, false);
      await navigate(ctx, "ks-nav-layout", "Navigate to Layout");
      await runGridScrollSuite(ctx);
    },
  },
  "layout-observer": {
    ...KITCHEN_SINK,
    async run(ctx) {
      const idle = await ctx.evalJs(ctx.cdp, `({ active: window.__nvController?.has_layout_observer(), count: window.__nvController?.layout_observer_count() })`);
      if (idle.active !== false || idle.count !== 0) {
        throw new Error(`Expected zero ResizeObserver on Overview before Layout mounts, got ${JSON.stringify(idle)}`);
      }
      await navigate(ctx, "ks-nav-layout", "Navigate to Layout");
      await runLayoutObserverCheck(ctx);
      await navigate(ctx, "ks-nav-overview", "Return to Overview");
      await ctx.waitForCondition(
        ctx.cdp,
        "Lazy ResizeObserver fully disconnected after leaving Layout",
        () =>
          window.__nvController?.has_layout_observer() === false &&
          window.__nvController?.layout_observer_count() === 0
      );
    },
  },
  "canvas-dpr": {
    bundle: "dev",
    url: "?app=studio&ws=off&bundle=dev",
    ready: STUDIO_DEV_READY,
    run: (ctx) => runCanvasLiveDprSuite(ctx),
  },
  "canvas-parity": {
    bundle: "dev",
    url: "?app=studio&ws=off&bundle=dev",
    ready: STUDIO_DEV_READY,
    run: (ctx) => runCanvasParitySuite(ctx),
  },
  "charts-parity": {
    bundle: "dev",
    url: "?app=studio&ws=off&bundle=dev",
    ready: STUDIO_DEV_READY,
    run: (ctx) => runChartsParitySuite(ctx),
  },
  linking: {
    bundle: "dev",
    url: "?app=studio&ws=off&bundle=dev",
    ready: STUDIO_DEV_READY,
    run: (ctx) => runLinkingWebSuite(ctx),
  },
  clipboard: {
    bundle: "dev",
    url: "?app=studio&ws=off&bundle=dev",
    ready: STUDIO_DEV_READY,
    run: (ctx) => runClipboardWebSuite(ctx),
  },
  filesystem: {
    bundle: "dev",
    url: "?app=studio&ws=off&bundle=dev&reset=1",
    ready: STUDIO_DEV_READY,
    run: (ctx) => runFilesystemWebSuite(ctx),
  },
  conformance: {
    bundle: "dev",
    url: "?app=studio&ws=off&bundle=dev",
    ready: STUDIO_DEV_READY,
    run: (ctx) => runHostConformanceWebSuite(ctx),
  },
  "pack-conformance": {
    bundle: "dev",
    url: "?app=studio&ws=off&bundle=dev",
    ready: STUDIO_DEV_READY,
    run: (ctx) => runPackConformanceWebSuite(ctx),
  },
  "native-component": {
    bundle: "dev",
    url: "?app=studio&ws=off&bundle=dev",
    ready: STUDIO_DEV_READY,
    run: (ctx) => runNativeComponentWebSuite(ctx),
  },
  camera: {
    ...KITCHEN_SINK,
    run: (ctx) => runCameraWebSuite(ctx),
  },
  "tv-gamepad": {
    ...KITCHEN_SINK,
    run: (ctx) => runTvGamepadE2eSuite(ctx),
  },
  gestures: {
    bundle: "dev",
    url: "?app=studio&ws=off&bundle=dev",
    ready: STUDIO_DEV_READY,
    run: (ctx) => runGesturesWebSuite(ctx),
  },
  "tv-probes": {
    bundle: "dev",
    url: "?app=studio&ws=off&bundle=dev",
    ready: STUDIO_DEV_READY,
    run: (ctx) => runTvLiveProbesSuite(ctx),
  },
  "storage-persistence": {
    bundle: "studio",
    url: "?app=studio&ws=off&reset=1",
    ready: () =>
      window.__nvBundle === "studio" && window.__nvController?.app_name === "StudioWorkspaceApp",
    run: (ctx) => runStudioStoragePersistenceSuite(ctx),
  },
  "studio-stream": {
    bundle: "studio",
    url: "?app=studio&ws=off&reset=1",
    ready: () =>
      window.__nvBundle === "studio" && window.__nvController?.app_name === "StudioWorkspaceApp",
    async run(ctx) {
      await ctx.clickElement(ctx.cdp, `document.querySelector('[data-testid="nav-stream"]')`, "nav-stream");
      await ctx.waitForCondition(ctx.cdp, "100k Stream view rendered", () =>
        Boolean(document.querySelector('[data-testid="stream-viewport"]'))
      );
      const count0 = await ctx.evalJs(ctx.cdp, `document.querySelectorAll('[data-testid^="stream-row-"]').length`);
      await ctx.clickElement(ctx.cdp, `document.querySelector('[data-testid="stream-jump-50k"]')`, "stream-jump-50k");
      await ctx.waitForCondition(ctx.cdp, "100k Stream jumped to #50k (STR-50000)", () =>
        (document.getElementById("app")?.innerText || "").includes("STR-50000")
      );
      const count50k = await ctx.evalJs(ctx.cdp, `document.querySelectorAll('[data-testid^="stream-row-"]').length`);
      await ctx.clickElement(ctx.cdp, `document.querySelector('[data-testid="stream-row-50000"]')`, "expand STR-50000");
      await ctx.capturePng(ctx.cdp, ctx.qaDir, "studio-stream-50k");
      await ctx.clickElement(ctx.cdp, `document.querySelector('[data-testid="stream-toggle-heights"]')`, "toggle Var H");
      await ctx.waitForCondition(ctx.cdp, "100k Stream toggled to O(1) FixedH", () =>
        (document.querySelector('[data-testid="stream-window-readout"]')?.innerText || "").includes("O(1) FixedH")
      );
      await ctx.clickElement(ctx.cdp, `document.querySelector('[data-testid="stream-jump-end"]')`, "stream-jump-end");
      await ctx.waitForCondition(ctx.cdp, "100k Stream jumped to #99,999 (STR-99999)", () =>
        (document.getElementById("app")?.innerText || "").includes("STR-99999")
      );
      const countEnd = await ctx.evalJs(ctx.cdp, `document.querySelectorAll('[data-testid^="stream-row-"]').length`);
      await ctx.capturePng(ctx.cdp, ctx.qaDir, "studio-stream-end");
      if (!(count0 > 0 && count0 <= 40 && count50k <= 40 && countEnd <= 40)) {
        throw new Error(`Expected O(viewport) Studio 100k stream DOM rows, got ${count0}/${count50k}/${countEnd}`);
      }
      console.log(`    PASS Studio 100k Stream (DOM rows: ${count0}/${count50k}/${countEnd}, #50k expanded, VarH->FixedH, #99,999)`);
    },
  },
};

/** The suite selected by `NV_E2E_ONLY` (with its `name`), `null` when unset; throws on an unknown name. */
export function onlySuite() {
  const name = process.env.NV_E2E_ONLY;
  if (!name) return null;
  const suite = ONLY_SUITES[name];
  if (!suite) {
    throw new Error(`Unknown NV_E2E_ONLY=${name}; expected one of: ${Object.keys(ONLY_SUITES).join(", ")}`);
  }
  return { name, ...suite };
}
