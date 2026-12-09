/**
 * Live headless Chrome CDP E2E suite: Canonical 96×96 Cross-Host Canvas2D Pixel Parity.
 *
 * Mounts the single-sourced 12-op / 68-word `DrawList` through `WebBackend` + `CanvasWebSystem`
 * (`WebCanvas2dPainter`), reads back live Chrome `<canvas>` RGBA pixels at 1.0x DPR, verifies all
 * 12 canonical probes via Rust `nativeview_canvas::parity::verify_canonical_parity_96x96`, and
 * compares all 9,216 pixels against Skia's blessed `parity_96x96.png` golden.
 */

import path from "node:path";
import { WEB_SHELL_DIR } from "../helpers.mjs";
import { compareRgbaToGoldenPng } from "../golden_png.mjs";

const REPO_ROOT = path.resolve(WEB_SHELL_DIR, "../..");
const GOLDEN_PNG = path.join(REPO_ROOT, "packages/modules/canvas/skia/tests/goldens/parity_96x96.png");

export async function runCanvasParitySuite({ cdp, evalJs }) {
  console.log("==> [Canvas 96x96 Parity] Verifying live Chrome Canvas2D against canonical fixture & Skia golden...");
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 1280,
    height: 840,
    deviceScaleFactor: 1.0,
    mobile: false,
  });

  try {
    const mountRes = await evalJs(cdp, `window.__nvWasmMod.nv_probe_canvas_parity_mount()`);
    if (typeof mountRes !== "string" || !mountRes.startsWith("PASS:")) {
      throw new Error(`nv_probe_canvas_parity_mount failed: ${mountRes}`);
    }

    const readback = await evalJs(
      cdp,
      `(() => {
        const c = document.querySelector('#nv-canvas-parity-probe canvas');
        if (!c) return { error: 'missing #nv-canvas-parity-probe canvas' };
        const ctx = c.getContext('2d');
        const img = ctx.getImageData(0, 0, c.width, c.height);
        const probeRes = window.__nvWasmMod.nv_probe_canvas_parity_verify(new Uint8Array(img.data.buffer));
        return {
          width: c.width,
          height: c.height,
          probeRes,
          rgba: Array.from(img.data),
        };
      })()`
    );

    if (readback.error) {
      throw new Error(`[CanvasParity] ${readback.error}`);
    }
    if (readback.width !== 96 || readback.height !== 96) {
      throw new Error(`[CanvasParity] expected 96x96 backing canvas, got ${readback.width}x${readback.height}`);
    }
    if (typeof readback.probeRes !== "string" || !readback.probeRes.startsWith("PASS:")) {
      throw new Error(`[CanvasParity] Rust probe verification failed: ${readback.probeRes}`);
    }

    const stats = compareRgbaToGoldenPng(
      new Uint8Array(readback.rgba),
      96,
      96,
      GOLDEN_PNG,
      { channelTol: 2, majorDelta: 32, maxDiffRatio: 0.04, maxMajorOutliers: 96, maxMeanAbs: 2.0 }
    );
    console.log(
      `    PASS Web Canvas2D 96x96 parity (${readback.probeRes}; golden diffRatio=${stats.diffRatio.toFixed(4)}, majorOutliers=${stats.majorOutliers}, meanAbs=${stats.meanAbs.toFixed(3)})`
    );
  } finally {
    await evalJs(cdp, `window.__nvWasmMod?.nv_probe_canvas_parity_unmount?.()`).catch(() => {});
    await cdp.send("Emulation.clearDeviceMetricsOverride").catch(() => {});
  }
}
