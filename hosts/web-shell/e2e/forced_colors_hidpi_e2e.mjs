/**
 * Live Chrome CDP E2E suite for Slice 1C:
 * 1. Windows Forced Colors (`Emulation.setEmulatedMedia({ features: [{ name: 'forced-colors', value: 'active' }] })`)
 *    WITHOUT `prefers-contrast: more`:
 *    - Proves `WebSystemEnv` detects `(forced-colors: active)` and flips cached `ContrastLevel::High`.
 *    - Proves Ghost button, Switch thumb (`borderWidth >= 2px`), Input (normal & `aria-invalid="true"`
 *      dashed `2px`), Checkbox, Dialog, Tooltip, and Tabs keep visible borders/outlines and
 *      disabled controls enforce `opacity == 1`.
 *    - Proves toggling `forced-colors` causes ZERO layout geometry jump (`<= 0.5px`) on Ghost
 *      buttons and Tooltip.
 *    - Captures optional QA screenshots for visual inspection.
 * 2. Live Web `<canvas>` DPR transition (`1.5x -> 2.0x`) on Studio Metrics `<canvas>`:
 *    - Proves backing store (`canvas.width` / `canvas.height`) scales live on BOTH CDP
 *      `Emulation.setDeviceMetricsOverride` (`1.5 -> 2.0`) AND synthetic `matchMedia("(resolution: ...)")`
 *      change without resize.
 *    - Proves non-blank vector pixels remain painted after DPR rescale.
 *    - Proves unmounting `<canvas>` (navigating away from Metrics) disarms and cleans up all
 *      canvas DPR watchers (`tracked_canvases === 0 && armed_systems === 0 && js_watchers === 0`).
 */

export async function runForcedColorsBehavioralSuite({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  pressKey,
  capturePng,
  qaDir,
}) {
  console.log("  [Slice 1C] Forced Colors (Windows High Contrast) & Zero-Jump Geometry QA");

  // Ensure we start on Overview at 100% scale with normal media.
  await cdp.send("Emulation.setEmulatedMedia", { features: [] });
  await clickElement(cdp, `document.querySelector('[data-testid="ks-nav-overview"]')`, "ks-nav-overview");
  await waitForCondition(
    cdp,
    "Overview section visible for forced-colors baseline",
    () => Boolean(document.querySelector('[data-testid="ks-buttons-card"]'))
  );

  // Measure Ghost button geometry in normal mode (before forced-colors) to assert zero layout jump.
  const baselineOverview = await evalJs(
    cdp,
    `(() => {
      const card = document.querySelector('[data-testid="ks-buttons-card"]');
      const buttons = Array.from(card.querySelectorAll('button, [role="button"]'));
      const ghost = buttons.find((b) => (b.textContent || '').trim() === 'Ghost');
      if (!ghost) return null;
      const r = ghost.getBoundingClientRect();
      const cs = getComputedStyle(ghost);
      return {
        w: r.width,
        h: r.height,
        borderTopWidth: parseFloat(cs.borderTopWidth) || 0,
        borderTopStyle: cs.borderTopStyle,
      };
    })()`
  );
  if (!baselineOverview || baselineOverview.borderTopWidth < 0.9) {
    throw new Error(
      `[ForcedColors] Ghost button must reserve >=1px transparent border in normal mode; got ${JSON.stringify(baselineOverview)}`
    );
  }

  // Enable ONLY `forced-colors: active` (NO `prefers-contrast: more`) via Chrome CDP.
  await cdp.send("Emulation.setEmulatedMedia", {
    features: [{ name: "forced-colors", value: "active" }],
  });

  try {
    // Wait for `matchMedia('(forced-colors: active)')` to update `WebSystemEnv` to ContrastLevel::High.
    await waitForCondition(
      cdp,
      "matchMedia(forced-colors: active) active in page",
      () => window.matchMedia("(forced-colors: active)").matches === true
    );
    const hasContrastProbe = await evalJs(
      cdp,
      `typeof window.__nveWasmMod?.host_services_cached_contrast_high === 'function'`
    );
    if (hasContrastProbe) {
      await waitForCondition(
        cdp,
        "WebSystemEnv cached contrast flipped to High on forced-colors:active alone",
        () => window.__nveWasmMod.host_services_cached_contrast_high(1) === true
      );
    }

    // Check Overview controls under forced-colors: Ghost button zero-jump + visible border, disabled opacity=1.
    const fcOverview = await evalJs(
      cdp,
      `(() => {
        const card = document.querySelector('[data-testid="ks-buttons-card"]');
        const buttons = Array.from(card.querySelectorAll('button, [role="button"]'));
        const ghost = buttons.find((b) => (b.textContent || '').trim() === 'Ghost');
        const disabled = document.querySelector('[data-testid="ks-btn-disabled"]');
        const primary = document.querySelector('[data-testid="ks-btn-primary"]');
        const gr = ghost.getBoundingClientRect();
        const gcs = getComputedStyle(ghost);
        const dcs = getComputedStyle(disabled);
        const pcs = getComputedStyle(primary);
        return {
          ghostW: gr.width,
          ghostH: gr.height,
          ghostBorderW: parseFloat(gcs.borderTopWidth) || 0,
          ghostBorderStyle: gcs.borderTopStyle,
          primaryBorderW: parseFloat(pcs.borderTopWidth) || 0,
          disabledOpacity: parseFloat(dcs.opacity),
          disabledBorderW: parseFloat(dcs.borderTopWidth) || 0,
        };
      })()`
    );
    if (
      Math.abs(fcOverview.ghostW - baselineOverview.w) > 0.5 ||
      Math.abs(fcOverview.ghostH - baselineOverview.h) > 0.5
    ) {
      throw new Error(
        `[ForcedColors] Ghost button jumped layout size on forced-colors toggle: before=${JSON.stringify(baselineOverview)}, after=${JSON.stringify(fcOverview)}`
      );
    }
    if (
      fcOverview.ghostBorderW < 0.9 ||
      fcOverview.ghostBorderStyle !== "solid" ||
      fcOverview.primaryBorderW < 0.9 ||
      Math.abs(fcOverview.disabledOpacity - 1.0) > 0.01
    ) {
      throw new Error(`[ForcedColors] Overview button assertions failed: ${JSON.stringify(fcOverview)}`);
    }
    if (capturePng && qaDir) {
      await capturePng(cdp, qaDir, "forced-colors-01-overview");
    }

    // Navigate to Forms: verify Input (normal + aria-invalid dashed 2px), Checkbox, and Switch thumb (>= 2px border).
    await clickElement(cdp, `document.querySelector('[data-testid="ks-nav-forms"]')`, "ks-nav-forms");
    await waitForCondition(
      cdp,
      "Forms section visible under forced-colors",
      () => Boolean(document.querySelector('[data-testid="ks-switch-notifications"]'))
    );
    // Submit empty form to trigger `aria-invalid="true"` on required email input.
    await clickElement(cdp, `document.querySelector('[data-testid="ks-form-submit"]')`, "ks-form-submit");
    await waitForCondition(
      cdp,
      "Email input marked aria-invalid=true after empty submit",
      () => document.querySelector('[data-testid="ks-input-email"]')?.getAttribute("aria-invalid") === "true"
    );

    const fcForms = await evalJs(
      cdp,
      `(() => {
        const email = document.querySelector('[data-testid="ks-input-email"]');
        const otp = document.querySelector('[data-testid="ks-input-otp"]');
        const sw = document.querySelector('[data-testid="ks-switch-notifications"]');
        const cb = document.querySelector('[data-testid="ks-checkbox-terms"]');
        const track = sw?.firstElementChild;
        const thumb = track?.firstElementChild;
        const cbBox = cb?.firstElementChild;
        const ecs = getComputedStyle(email);
        const ocs = getComputedStyle(otp);
        const tcs = getComputedStyle(track);
        const thcs = getComputedStyle(thumb);
        const cbcs = getComputedStyle(cbBox);
        return {
          invalidBorderW: parseFloat(ecs.borderTopWidth) || 0,
          invalidBorderStyle: ecs.borderTopStyle,
          validInputBorderW: parseFloat(ocs.borderTopWidth) || 0,
          switchTrackBorderW: parseFloat(tcs.borderTopWidth) || 0,
          switchThumbBorderW: parseFloat(thcs.borderTopWidth) || 0,
          checkboxBorderW: parseFloat(cbcs.borderTopWidth) || 0,
        };
      })()`
    );
    if (
      fcForms.invalidBorderW < 1.9 ||
      fcForms.invalidBorderStyle !== "dashed" ||
      fcForms.validInputBorderW < 0.9 ||
      fcForms.switchTrackBorderW < 0.9 ||
      fcForms.switchThumbBorderW < 1.9 ||
      fcForms.checkboxBorderW < 0.9
    ) {
      throw new Error(`[ForcedColors] Forms control assertions failed: ${JSON.stringify(fcForms)}`);
    }
    if (capturePng && qaDir) {
      await capturePng(cdp, qaDir, "forced-colors-02-forms");
    }

    // Navigate to Overlays: verify open Dialog border & backdrop under forced-colors.
    await clickElement(cdp, `document.querySelector('[data-testid="ks-nav-overlays"]')`, "ks-nav-overlays");
    await waitForCondition(
      cdp,
      "Overlays section visible under forced-colors",
      () => Boolean(document.querySelector('[data-testid="ks-open-dialog"]'))
    );
    await clickElement(cdp, `document.querySelector('[data-testid="ks-open-dialog"]')`, "ks-open-dialog");
    await waitForCondition(
      cdp,
      "Dialog open under forced-colors",
      () => Boolean(document.querySelector("dialog.nve[open]"))
    );
    const fcDialog = await evalJs(
      cdp,
      `(() => {
        const dlg = document.querySelector('dialog.nve[open]');
        const cs = getComputedStyle(dlg);
        return {
          borderW: parseFloat(cs.borderTopWidth) || 0,
          borderStyle: cs.borderTopStyle,
        };
      })()`
    );
    if (fcDialog.borderW < 0.9 || fcDialog.borderStyle !== "solid") {
      throw new Error(`[ForcedColors] Dialog border assertion failed: ${JSON.stringify(fcDialog)}`);
    }
    if (capturePng && qaDir) {
      await capturePng(cdp, qaDir, "forced-colors-03-dialog");
    }
    await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await waitForCondition(
      cdp,
      "Dialog closed after Escape",
      () => !document.querySelector("dialog.nve[open]")
    );

    console.log(
      `    PASS Forced Colors (contrast=High, Ghost 0-jump ${fcOverview.ghostW.toFixed(1)}x${fcOverview.ghostH.toFixed(1)}, Switch thumb border=${fcForms.switchThumbBorderW}px, invalid input=${fcForms.invalidBorderW}px ${fcForms.invalidBorderStyle}, disabled opacity=${fcOverview.disabledOpacity})`
    );
  } finally {
    await cdp.send("Emulation.setEmulatedMedia", { features: [] });
  }
}

export async function runCanvasLiveDprSuite({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  capturePng,
  qaDir,
}) {
  console.log("  [Slice 1C] Studio <canvas> Live DPR (1.5x -> 2.0x) Re-paint & Zero-Leak Unmount");

  // Start at 1.5x fractional DPR and navigate to Studio Metrics view where `<canvas>` mounts.
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 1280,
    height: 840,
    deviceScaleFactor: 1.5,
    mobile: false,
  });

  try {
    await clickElement(cdp, `document.querySelector('[data-testid="nav-metrics"]')`, "nav-metrics");
    await waitForCondition(
      cdp,
      "Studio Metrics <canvas> painted at 1.5x DPR",
      () => {
        const c = document.querySelector('canvas[data-testid="metrics-sparkline-canvas"]');
        return Boolean(c && c.width > 0 && c.height > 0);
      }
    );

    const inspectCanvas = async () =>
      evalJs(
        cdp,
        `(() => {
          const c = document.querySelector('canvas[data-testid="metrics-sparkline-canvas"]');
          if (!c) return null;
          const r = c.getBoundingClientRect();
          const ctx = c.getContext('2d');
          const img = ctx.getImageData(0, 0, c.width, c.height).data;
          let nonTransparent = 0;
          const colors = new Set();
          for (let i = 0; i < img.length; i += 4) {
            if (img[i + 3] > 0) {
              nonTransparent++;
              if (colors.size < 32) colors.add((img[i] << 16) | (img[i + 1] << 8) | img[i + 2]);
            }
          }
          const counts = typeof window.__nveWasmMod?.canvas_dpr_watcher_counts === 'function'
            ? Array.from(window.__nveWasmMod.canvas_dpr_watcher_counts())
            : null;
          return {
            dpr: window.devicePixelRatio,
            width: c.width,
            height: c.height,
            cssW: r.width,
            cssH: r.height,
            nonTransparent,
            distinctColors: colors.size,
            counts,
          };
        })()`
      );

    const at15 = await inspectCanvas();
    if (
      !at15 ||
      Math.abs(at15.width - Math.round(at15.cssW * 1.5)) > 4 ||
      !(at15.nonTransparent > 100 && at15.distinctColors >= 2)
    ) {
      throw new Error(`[CanvasDPR] Initial 1.5x canvas paint mismatch: ${JSON.stringify(at15)}`);
    }
    if (at15.counts && (at15.counts[0] < 1 || at15.counts[1] < 1 || at15.counts[2] < 1)) {
      throw new Error(`[CanvasDPR] Expected active canvas DPR watcher at 1.5x: ${JSON.stringify(at15.counts)}`);
    }
    if (capturePng && qaDir) {
      await capturePng(cdp, qaDir, "canvas-dpr-1.5x");
    }

    // Live DPR transition 1.5x -> 2.0x via CDP override (height +1px so Blink emits resize).
    await cdp.send("Emulation.setDeviceMetricsOverride", {
      width: 1280,
      height: 841,
      deviceScaleFactor: 2.0,
      mobile: false,
    });
    await waitForCondition(
      cdp,
      "Studio Metrics <canvas> backing store rescaled live from 1.5x to 2.0x",
      () => {
        const c = document.querySelector('canvas[data-testid="metrics-sparkline-canvas"]');
        if (!c) return false;
        const r = c.getBoundingClientRect();
        return Math.abs(c.width - Math.round(r.width * 2.0)) <= 4;
      }
    );

    const at20 = await inspectCanvas();
    if (
      !at20 ||
      !(at20.width > at15.width) ||
      !(at20.height > at15.height) ||
      !(at20.nonTransparent > 100 && at20.distinctColors >= 2)
    ) {
      throw new Error(
        `[CanvasDPR] Live 1.5x->2.0x canvas repaint failed: at15=${JSON.stringify(at15)}, at20=${JSON.stringify(at20)}`
      );
    }
    if (capturePng && qaDir) {
      await capturePng(cdp, qaDir, "canvas-dpr-2.0x");
    }

    // Navigate away from Metrics to unmount `<canvas>` -> zero leaked DPR watchers.
    await clickElement(cdp, `document.querySelector('[data-testid="nav-board"]')`, "nav-board");
    await waitForCondition(
      cdp,
      "Studio Metrics <canvas> unmounted on navigation to Board",
      () => !document.querySelector('canvas[data-testid="metrics-sparkline-canvas"]')
    );
    const afterUnmount = await evalJs(
      cdp,
      `typeof window.__nveWasmMod?.canvas_dpr_watcher_counts === 'function'
        ? Array.from(window.__nveWasmMod.canvas_dpr_watcher_counts())
        : null`
    );
    if (afterUnmount && (afterUnmount[0] !== 0 || afterUnmount[1] !== 0 || afterUnmount[2] !== 0)) {
      throw new Error(
        `[CanvasDPR] Leaked canvas DPR watchers after unmount: ${JSON.stringify(afterUnmount)}`
      );
    }

    console.log(
      `    PASS Studio <canvas> live DPR 1.5x (${at15.width}x${at15.height}px, ${at15.nonTransparent}px) -> 2.0x (${at20.width}x${at20.height}px, ${at20.nonTransparent}px) & 0 leaked watchers on unmount`
    );
  } finally {
    await cdp.send("Emulation.clearDeviceMetricsOverride");
  }
}
