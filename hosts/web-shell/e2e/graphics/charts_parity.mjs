/**
 * Live headless Chrome CDP E2E suite: Canonical 160x96 Cross-Host Charts Web SVG Pixel Parity.
 *
 * Mounts each canonical chart (`stacked_bar`, `area`, `heatmap`) through `WebBackend` +
 * `ChartWebSystem` (CSP-safe `<svg>` + `--nv-chart-*` CSS custom properties), captures live
 * Chrome pixels at 1.0x DPR via CDP `Page.captureScreenshot`, verifies every canonical probe via
 * Rust `nativeview_charts::parity`, and compares all 15,360 pixels against Skia's blessed goldens.
 */

import path from "node:path";
import { WEB_SHELL_DIR } from "../helpers.mjs";
import { compareRgbaToGoldenPng, decodePngBuffer } from "../golden_png.mjs";

const REPO_ROOT = path.resolve(WEB_SHELL_DIR, "../..");
const GOLDENS_DIR = path.join(REPO_ROOT, "packages/modules/charts/skia/tests/goldens");
const KINDS = ["stacked_bar", "area", "heatmap"];

export async function runChartsParitySuite({ cdp, evalJs }) {
  console.log("==> [Charts 160x96 Parity] Verifying live Chrome Web SVG against canonical fixtures & Skia goldens...");
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 1280,
    height: 840,
    deviceScaleFactor: 1.0,
    mobile: false,
  });
  await cdp.send("Emulation.setDefaultBackgroundColorOverride", {
    color: { r: 0, g: 0, b: 0, a: 0 },
  });

  await evalJs(
    cdp,
    `(() => {
      for (const el of document.body.children) {
        if (el.id !== 'nv-charts-parity-probe') {
          el.dataset.nvChartsPrevDisplay = el.style.display;
          el.style.display = 'none';
        }
      }
      window.__nvChartsPrevBg = [
        [document.documentElement.style.getPropertyValue('background'), document.documentElement.style.getPropertyPriority('background')],
        [document.body.style.getPropertyValue('background'), document.body.style.getPropertyPriority('background')],
      ];
      document.documentElement.style.setProperty('background', 'transparent', 'important');
      document.body.style.setProperty('background', 'transparent', 'important');
    })()`
  );

  try {
    for (const kind of KINDS) {
      const mountRes = await evalJs(cdp, `window.__nvWasmMod.nv_probe_charts_parity_mount(${JSON.stringify(kind)})`);
      if (typeof mountRes !== "string" || !mountRes.startsWith("PASS:")) {
        throw new Error(`nv_probe_charts_parity_mount(${kind}) failed: ${mountRes}`);
      }
      // Wait two animation frames so Chrome resolves styles and paints the live SVG.
      await evalJs(cdp, `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);

      const shot = await cdp.send("Page.captureScreenshot", {
        format: "png",
        clip: { x: 0, y: 0, width: 160, height: 96, scale: 1 },
        fromSurface: true,
      });
      const decoded = decodePngBuffer(Buffer.from(shot.data, "base64"), `chrome_${kind}_160x96.png`);
      if (decoded.width !== 160 || decoded.height !== 96) {
        throw new Error(`[ChartsParity:${kind}] expected 160x96 capture, got ${decoded.width}x${decoded.height}`);
      }

      const probeRes = await evalJs(
        cdp,
        `window.__nvWasmMod.nv_probe_charts_parity_verify(${JSON.stringify(kind)}, new Uint8Array(${JSON.stringify(Array.from(decoded.rgba))}))`
      );
      if (typeof probeRes !== "string" || !probeRes.startsWith("PASS:")) {
        throw new Error(`[ChartsParity:${kind}] Rust probe verification failed: ${probeRes}`);
      }

      const goldenPath = path.join(GOLDENS_DIR, `${kind}_160x96.png`);
      const stats = compareRgbaToGoldenPng(decoded.rgba, 160, 96, goldenPath, {
        channelTol: 2,
        majorDelta: 32,
        maxDiffRatio: 0.06,
        maxMajorOutliers: 96,
        maxMeanAbs: 1.5,
      });
      console.log(
        `    PASS Web SVG ${kind}_160x96 (${probeRes}; golden diffRatio=${stats.diffRatio.toFixed(4)}, majorOutliers=${stats.majorOutliers}, meanAbs=${stats.meanAbs.toFixed(3)})`
      );
    }
  } finally {
    await evalJs(
      cdp,
      `(() => {
        window.__nvWasmMod?.nv_probe_charts_parity_unmount?.();
        for (const el of document.body.children) {
          if ('nvChartsPrevDisplay' in el.dataset) {
            el.style.display = el.dataset.nvChartsPrevDisplay;
            delete el.dataset.nvChartsPrevDisplay;
          }
        }
        const restoreBg = (el, prev) => {
          if (prev && prev[0]) el.style.setProperty('background', prev[0], prev[1] || '');
          else el.style.removeProperty('background');
        };
        const saved = window.__nvChartsPrevBg;
        if (saved) {
          restoreBg(document.documentElement, saved[0]);
          restoreBg(document.body, saved[1]);
          delete window.__nvChartsPrevBg;
        } else {
          document.documentElement.style.removeProperty('background');
          document.body.style.removeProperty('background');
        }
      })()`
    ).catch(() => {});
    await cdp.send("Emulation.setDefaultBackgroundColorOverride", {}).catch(() => {});
    await cdp.send("Emulation.clearDeviceMetricsOverride").catch(() => {});
  }
}
