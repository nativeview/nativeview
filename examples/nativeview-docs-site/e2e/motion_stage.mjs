#!/usr/bin/env node
// Live Chrome CDP E2E & visual QA for `/docs/modules/motion/` (`module-motion` spring & FLIP stage).
// Importable by `run.mjs` (`runMotionStageScenarios`) or runnable standalone:
//   node examples/nativeview-docs-site/e2e/motion_stage.mjs <distDir> --shots-dir <dir>

import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import {
  assert,
  createPageCdp,
  findChromeBinary,
  launchHeadlessChrome,
  parseArgs,
  startStaticServer,
  stopChrome,
} from "./suites/harness.mjs";
import { realClick } from "./pass2.mjs";

function emulateScheme(cdp, scheme, reducedMotion = "no-preference") {
  return cdp.send("Emulation.setEmulatedMedia", {
    features: [
      { name: "prefers-color-scheme", value: scheme },
      { name: "prefers-contrast", value: "no-preference" },
      { name: "prefers-reduced-motion", value: reducedMotion },
    ],
  });
}

async function waitHydrated(cdp, label) {
  await cdp.waitFor(`!!window.__NV_DOCS__ || !!window.__NV_DOCS_ERROR__`, 12000, `${label} hydration`);
  const err = await cdp.eval(`window.__NV_DOCS_ERROR__ || null`);
  if (err) throw new Error(`${label}: hydration error: ${err}`);
}

async function openMotionPlayground(cdp) {
  await cdp.waitFor(
    `!!document.querySelector('[data-testid="docs-stage-module-motion"]') && !!document.querySelector('[data-testid="pg-mod-motion-root"]')`,
    5000,
    "motion InteractiveStage mounted"
  );
  await cdp.eval(`document.querySelector('[data-testid="docs-stage-module-motion"]')?.scrollIntoView({ block: "nearest" })`);
  await new Promise((r) => setTimeout(r, 150));
}

export async function runMotionStageScenarios({
  createPageCdp: makePage,
  debugPort,
  origin,
  shotsDir,
  path: pathMod,
  assert: assertFn,
}) {
  console.log("==> Motion Stage: spring lab, drag physics, FLIP reorder/expand, reduced motion, Light/Dark & Mobile QA");

  // 1. Desktop Dark (1440x900): hydration, baseline capture, interactive checks, mid-interaction & reduced captures.
  {
    const { cdp } = await makePage(debugPort);
    await cdp.setViewport(1440, 900, false, 1);
    await emulateScheme(cdp, "dark");
    await cdp.navigate(`${origin}/docs/modules/motion/`);
    await waitHydrated(cdp, "/docs/modules/motion desktop dark");

    const hyd = await cdp.eval(`({
      mismatches: window.__NV_DOCS__.mismatches,
      replaced: window.__NV_DOCS__.replaced_nodes,
      overflow: document.documentElement.scrollWidth - window.innerWidth,
    })`);
    assertFn(hyd.mismatches === 0 && hyd.replaced === 0, `motion hydration: ${JSON.stringify(hyd)}`);
    assertFn(hyd.overflow <= 0, `motion desktop overflow=${hyd.overflow}`);

    await openMotionPlayground(cdp);

    const geom = await cdp.eval(`(() => {
      const box = (id) => {
        const el = document.querySelector('[data-testid="' + id + '"]');
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return { x: Math.round(r.left), y: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height) };
      };
      const curveEl = document.querySelector('[data-testid="pg-mod-motion-curve"]');
      const svg = curveEl?.tagName?.toLowerCase() === "svg" ? curveEl : curveEl?.querySelector("svg");
      const readout = document.querySelector('[data-testid="pg-mod-motion-readout"]')?.textContent || "";
      return {
        stage: box("docs-stage-module-motion"),
        root: box("pg-mod-motion-root"),
        well: box("pg-mod-motion-well"),
        puck: box("pg-mod-motion-puck"),
        curve: box("pg-mod-motion-curve"),
        svgPaths: svg ? svg.querySelectorAll("path").length : 0,
        readout,
        overflow: document.documentElement.scrollWidth - window.innerWidth,
      };
    })()`);
    assertFn(geom.stage && geom.stage.w >= 380 && geom.stage.w <= 420, `desktop sticky InteractiveStage width ~400px: ${JSON.stringify(geom.stage)}`);
    assertFn(geom.root && geom.root.w >= 360 && geom.root.h >= 340 && geom.root.h <= 500, `stage root bounds: ${JSON.stringify(geom.root)}`);
    assertFn(geom.puck && geom.puck.w >= 30 && geom.puck.h >= 30, `puck bounds: ${JSON.stringify(geom.puck)}`);
    assertFn(geom.svgPaths >= 4, `spring SVG paths: ${geom.svgPaths}`);
    assertFn(geom.readout.includes("Snappy"), `initial readout: ${geom.readout}`);
    assertFn(geom.overflow <= 0, `desktop dark overflow after opening stage: ${geom.overflow}`);

    await cdp.capturePng(pathMod.join(shotsDir, "motion-desktop-dark.png"));

    // Interactive preset switch -> Bouncy + capture puck motion.
    const puckBefore = await cdp.eval(`document.querySelector('[data-testid="pg-mod-motion-puck"]').getBoundingClientRect().left`);
    await realClick(cdp, `[data-testid="pg-mod-motion-preset-bouncy"]`);
    await cdp.waitFor(`(document.querySelector('[data-testid="pg-mod-motion-readout"]')?.textContent || "").includes("Bouncy")`, 3000, "Bouncy readout");
    await new Promise((r) => setTimeout(r, 120));
    const puckAfterBouncy = await cdp.eval(`document.querySelector('[data-testid="pg-mod-motion-puck"]').getBoundingClientRect().left`);
    assertFn(Math.abs(puckAfterBouncy - puckBefore) > 20, `puck should animate on preset switch: before=${puckBefore} after=${puckAfterBouncy}`);

    // Real pointer drag on the puck via WebGestureSystem + DragController.
    const puckCenter = await cdp.eval(`(() => {
      const r = document.querySelector('[data-testid="pg-mod-motion-puck"]').getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    })()`);
    await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: puckCenter.x, y: puckCenter.y, button: "left", clickCount: 1 });
    for (let step = 1; step <= 6; step++) {
      await cdp.send("Input.dispatchMouseEvent", {
        type: "mouseMoved",
        x: puckCenter.x - step * 24,
        y: puckCenter.y,
        buttons: 1,
      });
      await new Promise((r) => setTimeout(r, 16));
    }
    const puckDragged = await cdp.eval(`document.querySelector('[data-testid="pg-mod-motion-puck"]').getBoundingClientRect().left`);
    await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: puckCenter.x - 144, y: puckCenter.y, button: "left", clickCount: 1 });
    assertFn(puckDragged < puckAfterBouncy - 30, `puck should follow pointer drag: start=${puckAfterBouncy} dragged=${puckDragged}`);

    // Wait for drag snap to settle on detent 0 (left), then verify the VERY FIRST click on the puck
    // fires impulse to detent 2 (right) rather than being swallowed by a stale drag flag.
    await cdp.waitFor(
      `parseFloat(getComputedStyle(document.querySelector('[data-testid="pg-mod-motion-detent-0"] > div')).width) >= 7.5`,
      3000,
      "drag release snaps to detent 0 without triggering impulse",
    );
    await new Promise((r) => setTimeout(r, 250));
    const puckBeforeFirstClick = await cdp.eval(`document.querySelector('[data-testid="pg-mod-motion-puck"]').getBoundingClientRect().left`);
    await realClick(cdp, `[data-testid="pg-mod-motion-puck"]`);
    await cdp.waitFor(
      `parseFloat(getComputedStyle(document.querySelector('[data-testid="pg-mod-motion-detent-2"] > div')).width) >= 7.5`,
      3000,
      "first click after drag immediately triggers impulse to detent 2",
    );
    await new Promise((r) => setTimeout(r, 120));
    const puckAfterFirstClick = await cdp.eval(`document.querySelector('[data-testid="pg-mod-motion-puck"]').getBoundingClientRect().left`);
    assertFn(
      puckAfterFirstClick > puckBeforeFirstClick + 40,
      `first post-drag click should move puck right: before=${puckBeforeFirstClick} after=${puckAfterFirstClick}`,
    );

    // Verify center detent 1 is clickable (not obscured by the non-translated puck wrapper)
    // from both detent 2 and detent 0.
    await new Promise((r) => setTimeout(r, 250));
    await realClick(cdp, `[data-testid="pg-mod-motion-detent-1"]`);
    await cdp.waitFor(
      `parseFloat(getComputedStyle(document.querySelector('[data-testid="pg-mod-motion-detent-1"] > div')).width) >= 7.5`,
      3000,
      "clicking center detent 1 from detent 2 activates detent 1",
    );
    await realClick(cdp, `[data-testid="pg-mod-motion-detent-0"]`);
    await cdp.waitFor(
      `parseFloat(getComputedStyle(document.querySelector('[data-testid="pg-mod-motion-detent-0"] > div')).width) >= 7.5`,
      3000,
      "clicking detent 0 moves puck left",
    );
    await new Promise((r) => setTimeout(r, 250));
    await realClick(cdp, `[data-testid="pg-mod-motion-detent-1"]`);
    await cdp.waitFor(
      `parseFloat(getComputedStyle(document.querySelector('[data-testid="pg-mod-motion-detent-1"] > div')).width) >= 7.5`,
      3000,
      "clicking center detent 1 from detent 0 activates detent 1",
    );

    // FLIP reorder + chip expand, then capture mid-interaction shot while animations & expanded state show.
    await realClick(cdp, `[data-testid="pg-mod-motion-reorder"]`);
    await cdp.waitFor(
      `document.querySelector('[data-testid="pg-mod-motion-grid"] [data-testid^="pg-mod-motion-chip-"]')?.dataset?.testid === "pg-mod-motion-chip-3"`,
      3000,
      "FLIP reorder moves Group chip first"
    );
    await realClick(cdp, `[data-testid="pg-mod-motion-chip-2"]`);
    await cdp.waitFor(`(document.querySelector('[data-testid="pg-mod-motion-flip-status"]')?.textContent || "") === "Expanded: FLIP"`, 3000, "FLIP chip expanded");
    await new Promise((r) => setTimeout(r, 80));
    await cdp.capturePng(pathMod.join(shotsDir, "motion-desktop-mid-interaction.png"));

    // Toggle reduced motion and capture.
    await realClick(cdp, `[data-testid="pg-mod-motion-reduced"]`);
    await cdp.waitFor(`(document.querySelector('[data-testid="pg-mod-motion-readout"]')?.textContent || "").includes("Reduced motion")`, 3000, "Reduced motion readout");
    await new Promise((r) => setTimeout(r, 120));
    await cdp.capturePng(pathMod.join(shotsDir, "motion-desktop-reduced.png"));

    assertFn(cdp.consoleErrors.length === 0, `motion desktop dark console errors: ${cdp.consoleErrors.join(" | ")}`);
    cdp.close();
  }

  // 2. Desktop Light (1440x900).
  {
    const { cdp } = await makePage(debugPort);
    await cdp.setViewport(1440, 900, false, 1);
    await emulateScheme(cdp, "light");
    await cdp.navigate(`${origin}/docs/modules/motion/`);
    await waitHydrated(cdp, "/docs/modules/motion desktop light");
    await openMotionPlayground(cdp);
    await cdp.capturePng(pathMod.join(shotsDir, "motion-desktop-light.png"));
    assertFn(cdp.consoleErrors.length === 0, `motion desktop light console errors: ${cdp.consoleErrors.join(" | ")}`);
    cdp.close();
  }

  // 3. Mobile Dark & Light (390x844).
  for (const scheme of ["dark", "light"]) {
    const { cdp } = await makePage(debugPort);
    await cdp.setViewport(390, 844, true, 2);
    await emulateScheme(cdp, scheme);
    await cdp.navigate(`${origin}/docs/modules/motion/`);
    await waitHydrated(cdp, `/docs/modules/motion mobile ${scheme}`);
    await openMotionPlayground(cdp);
    const mobileOverflow = await cdp.eval(`document.documentElement.scrollWidth - window.innerWidth`);
    assertFn(mobileOverflow <= 0, `motion mobile ${scheme} overflow=${mobileOverflow}`);
    await cdp.capturePng(pathMod.join(shotsDir, `motion-mobile-${scheme}.png`));
    assertFn(cdp.consoleErrors.length === 0, `motion mobile ${scheme} console errors: ${cdp.consoleErrors.join(" | ")}`);
    cdp.close();
  }

  console.log("    ✓ Motion Stage verified across Desktop/Mobile × Light/Dark + drag + FLIP + reduced motion");
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  const { distDir, shotsDir, basePath } = parseArgs(process.argv.slice(2));
  assert(fs.existsSync(path.join(distDir, "index.html")), `Missing ${distDir}/index.html`);
  fs.mkdirSync(shotsDir, { recursive: true });

  const chromeBin = findChromeBinary();
  const { server, port } = await startStaticServer(distDir, basePath);
  const origin = `http://127.0.0.1:${port}${basePath}`;
  const chrome = await launchHeadlessChrome(chromeBin);
  try {
    await runMotionStageScenarios({ createPageCdp, debugPort: chrome.debugPort, origin, shotsDir, path, assert });
  } finally {
    await stopChrome(chrome);
    server.close();
  }
}
