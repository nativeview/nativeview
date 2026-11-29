/**
 * Live Chrome CDP E2E suite for Slice 1C:
 * 1. Windows Forced Colors (`Emulation.setEmulatedMedia({ features: [{ name: 'forced-colors', value: 'active' }] })`)
 *    WITHOUT `prefers-contrast: more`:
 *    - Proves `WebSystemEnv` detects `(forced-colors: active)` and flips cached `ContrastLevel::High`.
 *    - Proves Ghost button, Switch thumb (`borderWidth >= 2px`), Input (normal & `aria-invalid="true"`
 *      dashed `2px`), Checkbox, Dialog, Tooltip, and Tabs keep visible borders/outlines,
 *      `:focus-visible` renders a `>= 2px solid` outline, disabled controls enforce `opacity == 1`,
 *      and disabled `GrayText` beats checked/selected/invalid state highlights in real Blink cascade.
 *    - Proves toggling `forced-colors` causes ZERO layout geometry jump (`<= 0.5px`) on both
 *      Ghost buttons and Tooltip.
 *    - Captures optional QA screenshots for visual inspection.
 * 2. Live Web `<canvas>` DPR transitions on Studio Metrics `<canvas>`:
 *    - Proves backing store (`canvas.width` / `canvas.height`) scales live on BOTH:
 *      (a) pure `matchMedia("(resolution: <dpr>dppx)")` change (`1.5x -> 2.0x -> 2.5x`) with
 *          ZERO `resize` events, asserting `canvas_dpr_watcher_counts()[3]` (`mql_fires`) increments
 *          and stale MQL listeners are detached on re-arm, AND
 *      (b) real CDP `Emulation.setDeviceMetricsOverride` (`1.5x -> 2.0x`).
 *    - Proves non-blank vector pixels remain painted after every DPR rescale.
 *    - Proves unmounting `<canvas>` (navigating away from Metrics) disarms and cleans up all
 *      canvas DPR watchers (`tracked_canvases === 0 && armed_systems === 0 && js_watchers === 0`)
 *      and detaches the final MQL listener.
 */

/**
 * Focuses the Kitchen Sink Tooltip trigger, waits until the bubble is open AND its anchored
 * geometry is settled (identical rect over 5 consecutive animation frames, so the async anchor
 * positioning pass has applied `max-width`/`left`/`top`), measures it, then blurs and waits for close.
 */
async function measureOpenTooltip({ cdp, evalJs, waitForCondition }, label) {
  await evalJs(cdp, `document.querySelector('[data-testid="ks-tooltip-trigger"]')?.focus()`);
  await waitForCondition(
    cdp,
    `Tooltip bubble open (${label})`,
    () => Boolean(document.querySelector('[data-testid="ks-tooltip-bubble"]')?.matches(":popover-open"))
  );
  const measured = await evalJs(
    cdp,
    `(async () => {
      const frame = () => new Promise((r) => requestAnimationFrame(() => r()));
      const read = () => {
        const tip = document.querySelector('[data-testid="ks-tooltip-bubble"]');
        const trigger = document.querySelector('[data-testid="ks-tooltip-trigger"]');
        if (!tip || !trigger) return null;
        const r = tip.getBoundingClientRect();
        const t = trigger.getBoundingClientRect();
        const cs = getComputedStyle(tip);
        return {
          w: r.width,
          h: r.height,
          borderTopWidth: parseFloat(cs.borderTopWidth) || 0,
          borderTopStyle: cs.borderTopStyle,
          maxWidth: cs.maxWidth,
          placement: tip.dataset.placement || null,
          trigger: [t.x, t.y, t.width, t.height].map((v) => +v.toFixed(2)),
          viewport: [innerWidth, innerHeight, +scrollY.toFixed(2)],
        };
      };
      let prev = null;
      let stable = 0;
      for (let i = 0; i < 120 && stable < 5; i++) {
        await frame();
        const cur = read();
        const same = cur && prev && cur.w === prev.w && cur.h === prev.h && cur.maxWidth === prev.maxWidth;
        stable = same ? stable + 1 : 0;
        prev = cur;
      }
      return prev && { ...prev, settled: stable >= 5 };
    })()`
  );
  await evalJs(cdp, `document.querySelector('[data-testid="ks-tooltip-trigger"]')?.blur()`);
  await waitForCondition(
    cdp,
    `Tooltip bubble closed after blur (${label})`,
    () => !document.querySelector('[data-testid="ks-tooltip-bubble"]')
  );
  return measured;
}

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

  // Measure Tooltip geometry in normal mode (before forced-colors) to assert zero layout jump.
  await clickElement(cdp, `document.querySelector('[data-testid="ks-nav-overlays"]')`, "ks-nav-overlays baseline");
  await waitForCondition(
    cdp,
    "Overlays section visible for tooltip baseline",
    () => Boolean(document.querySelector('[data-testid="ks-tooltip-trigger"]'))
  );
  const baselineTooltip = await measureOpenTooltip({ cdp, evalJs, waitForCondition }, "normal mode");
  if (!baselineTooltip || baselineTooltip.borderTopWidth < 0.9) {
    throw new Error(
      `[ForcedColors] Tooltip must reserve >=1px border in normal mode; got ${JSON.stringify(baselineTooltip)}`
    );
  }

  // Return to Overview before enabling forced-colors.
  await clickElement(cdp, `document.querySelector('[data-testid="ks-nav-overview"]')`, "ks-nav-overview");
  await waitForCondition(
    cdp,
    "Overview section visible before enabling forced-colors",
    () => Boolean(document.querySelector('[data-testid="ks-buttons-card"]'))
  );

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

    // Trigger keyboard `:focus-visible` via real Tab key navigation inside Overview buttons card.
    await evalJs(cdp, `document.querySelector('[data-testid="ks-btn-primary"]')?.focus()`);
    await pressKey(cdp, { key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
    await waitForCondition(
      cdp,
      "Keyboard Tab activates :focus-visible under forced-colors",
      () => Boolean(document.activeElement && document.activeElement.matches(":focus-visible"))
    );

    // Check Overview controls under forced-colors: Ghost button zero-jump + visible border,
    // disabled opacity=1, and keyboard `:focus-visible` outline >= 2px solid.
    const fcOverview = await evalJs(
      cdp,
      `(() => {
        const card = document.querySelector('[data-testid="ks-buttons-card"]');
        const buttons = Array.from(card.querySelectorAll('button, [role="button"]'));
        const ghost = buttons.find((b) => (b.textContent || '').trim() === 'Ghost');
        const disabled = document.querySelector('[data-testid="ks-btn-disabled"]');
        const primary = document.querySelector('[data-testid="ks-btn-primary"]');
        const focused = document.activeElement;
        const gr = ghost.getBoundingClientRect();
        const gcs = getComputedStyle(ghost);
        const dcs = getComputedStyle(disabled);
        const pcs = getComputedStyle(primary);
        const fcs = focused ? getComputedStyle(focused) : null;
        return {
          ghostW: gr.width,
          ghostH: gr.height,
          ghostBorderW: parseFloat(gcs.borderTopWidth) || 0,
          ghostBorderStyle: gcs.borderTopStyle,
          primaryBorderW: parseFloat(pcs.borderTopWidth) || 0,
          disabledOpacity: parseFloat(dcs.opacity),
          disabledBorderW: parseFloat(dcs.borderTopWidth) || 0,
          focusVisibleMatched: Boolean(focused && focused.matches(':focus-visible')),
          focusOutlineW: fcs ? parseFloat(fcs.outlineWidth) || 0 : 0,
          focusOutlineStyle: fcs ? fcs.outlineStyle : null,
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
      Math.abs(fcOverview.disabledOpacity - 1.0) > 0.01 ||
      !fcOverview.focusVisibleMatched ||
      fcOverview.focusOutlineW < 1.9 ||
      fcOverview.focusOutlineStyle !== "solid"
    ) {
      throw new Error(`[ForcedColors] Overview button/focus-visible assertions failed: ${JSON.stringify(fcOverview)}`);
    }
    if (capturePng && qaDir) {
      await capturePng(cdp, qaDir, "forced-colors-01-overview");
    }

    // Navigate to Forms: verify Input (normal + aria-invalid dashed 2px), Checkbox, Switch thumb
    // (>= 2px border), and disabled GrayText precedence over checked/selected/invalid in Blink.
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

        // Verify Tier-2 disabled GrayText beats checked, selected, and invalid in live Blink cascade.
        const probe = document.createElement('div');
        probe.style.cssText = 'position:fixed;left:-9999px;top:0;';
        probe.innerHTML = [
          '<button class="nve" disabled id="p-dis-btn">D</button>',
          '<div class="nve" role="switch" aria-checked="true"><div class="nve" id="p-en-sw" style="border:1px solid transparent"></div></div>',
          '<div class="nve" role="switch" aria-checked="true" aria-disabled="true"><div class="nve" id="p-dis-sw" style="border:1px solid transparent"></div></div>',
          '<button class="nve" role="tab" aria-selected="true" id="p-en-tab">T</button>',
          '<button class="nve" role="tab" aria-selected="true" aria-disabled="true" id="p-dis-tab">T</button>',
          '<input class="nve" aria-invalid="true" id="p-en-inv">',
          '<input class="nve" aria-invalid="true" disabled id="p-dis-inv">',
        ].join('');
        document.body.appendChild(probe);
        let cascade = null;
        try {
          const gray = getComputedStyle(probe.querySelector('#p-dis-btn')).borderTopColor;
          const enSw = getComputedStyle(probe.querySelector('#p-en-sw')).borderTopColor;
          const disSw = getComputedStyle(probe.querySelector('#p-dis-sw')).borderTopColor;
          const enTab = getComputedStyle(probe.querySelector('#p-en-tab')).borderTopColor;
          const disTab = getComputedStyle(probe.querySelector('#p-dis-tab')).borderTopColor;
          const enInv = getComputedStyle(probe.querySelector('#p-en-inv')).borderTopColor;
          const disInv = getComputedStyle(probe.querySelector('#p-dis-inv')).borderTopColor;
          cascade = { gray, enSw, disSw, enTab, disTab, enInv, disInv };
        } finally {
          probe.remove();
        }

        return {
          invalidBorderW: parseFloat(ecs.borderTopWidth) || 0,
          invalidBorderStyle: ecs.borderTopStyle,
          validInputBorderW: parseFloat(ocs.borderTopWidth) || 0,
          switchTrackBorderW: parseFloat(tcs.borderTopWidth) || 0,
          switchThumbBorderW: parseFloat(thcs.borderTopWidth) || 0,
          checkboxBorderW: parseFloat(cbcs.borderTopWidth) || 0,
          cascade,
        };
      })()`
    );
    if (
      fcForms.invalidBorderW < 1.9 ||
      fcForms.invalidBorderStyle !== "dashed" ||
      fcForms.validInputBorderW < 0.9 ||
      fcForms.switchTrackBorderW < 0.9 ||
      fcForms.switchThumbBorderW < 1.9 ||
      fcForms.checkboxBorderW < 0.9 ||
      !fcForms.cascade ||
      fcForms.cascade.disSw !== fcForms.cascade.gray ||
      fcForms.cascade.disSw === fcForms.cascade.enSw ||
      fcForms.cascade.disTab !== fcForms.cascade.gray ||
      fcForms.cascade.disTab === fcForms.cascade.enTab ||
      fcForms.cascade.disInv !== fcForms.cascade.gray ||
      fcForms.cascade.disInv === fcForms.cascade.enInv
    ) {
      throw new Error(`[ForcedColors] Forms/cascade assertions failed: ${JSON.stringify(fcForms)}`);
    }
    if (capturePng && qaDir) {
      await capturePng(cdp, qaDir, "forced-colors-02-forms");
    }

    // Navigate to Overlays: verify Tooltip zero-jump + border AND open Dialog border under forced-colors.
    await clickElement(cdp, `document.querySelector('[data-testid="ks-nav-overlays"]')`, "ks-nav-overlays");
    await waitForCondition(
      cdp,
      "Overlays section visible under forced-colors",
      () => Boolean(document.querySelector('[data-testid="ks-open-dialog"]'))
    );
    const fcTooltip = await measureOpenTooltip({ cdp, evalJs, waitForCondition }, "forced-colors");
    if (
      !fcTooltip ||
      !fcTooltip.settled ||
      !baselineTooltip.settled ||
      Math.abs(fcTooltip.w - baselineTooltip.w) > 0.5 ||
      Math.abs(fcTooltip.h - baselineTooltip.h) > 0.5 ||
      fcTooltip.borderTopWidth < 0.9 ||
      fcTooltip.borderTopStyle !== "solid"
    ) {
      throw new Error(
        `[ForcedColors] Tooltip zero-jump/border assertion failed: before=${JSON.stringify(baselineTooltip)}, after=${JSON.stringify(fcTooltip)}`
      );
    }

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

    // Navigate to Layout: verify Tabs visible borders and selected Tab Highlight distinction.
    await clickElement(cdp, `document.querySelector('[data-testid="ks-nav-layout"]')`, "ks-nav-layout");
    await waitForCondition(
      cdp,
      "Layout Tabs visible under forced-colors",
      () => Boolean(document.querySelector('[data-testid="ks-tabs-tab-architecture"]'))
    );
    const fcTabs = await evalJs(
      cdp,
      `(() => {
        const selected = document.querySelector('[data-testid="ks-tabs-tab-architecture"]');
        const list = selected?.closest('[role="tablist"]');
        const unselected = list ? Array.from(list.querySelectorAll('[role="tab"]')).find((t) => t !== selected) : null;
        if (!selected || !unselected) return null;
        const scs = getComputedStyle(selected);
        const ucs = getComputedStyle(unselected);
        return {
          selectedAttr: selected.getAttribute('aria-selected'),
          selectedBorderW: parseFloat(scs.borderTopWidth) || 0,
          selectedBorderStyle: scs.borderTopStyle,
          selectedBorderColor: scs.borderTopColor,
          unselectedBorderW: parseFloat(ucs.borderTopWidth) || 0,
          unselectedBorderStyle: ucs.borderTopStyle,
          unselectedBorderColor: ucs.borderTopColor,
        };
      })()`
    );
    if (
      !fcTabs ||
      fcTabs.selectedAttr !== "true" ||
      fcTabs.selectedBorderW < 0.9 ||
      fcTabs.selectedBorderStyle !== "solid" ||
      fcTabs.unselectedBorderW < 0.9 ||
      fcTabs.unselectedBorderStyle !== "solid" ||
      fcTabs.selectedBorderColor === fcTabs.unselectedBorderColor
    ) {
      throw new Error(`[ForcedColors] Tabs forced-colors assertion failed: ${JSON.stringify(fcTabs)}`);
    }

    console.log(
      `    PASS Forced Colors (contrast=High, Ghost 0-jump ${fcOverview.ghostW.toFixed(1)}x${fcOverview.ghostH.toFixed(1)}, Tooltip 0-jump ${fcTooltip.w.toFixed(1)}x${fcTooltip.h.toFixed(1)}, :focus-visible=${fcOverview.focusOutlineW}px, Tabs distinct Highlight, Switch thumb=${fcForms.switchThumbBorderW}px, invalid=${fcForms.invalidBorderW}px ${fcForms.invalidBorderStyle}, disabled GrayText precedence ok)`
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
  console.log("  [Slice 1C] Studio <canvas> Live DPR (matchMedia MQL + CDP 1.5x -> 2.0x) & Zero-Leak Unmount");

  // Start at 1.5x fractional DPR and capture `(resolution: <dpr>dppx)` MediaQueryList instances
  // created when Studio Metrics mounts `<canvas>` so we can test pure MQL transitions without resize.
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 1280,
    height: 840,
    deviceScaleFactor: 1.5,
    mobile: false,
  });

  await evalJs(
    cdp,
    `(() => {
      if (window.__nveCanvasOrigMatchMedia) return;
      const orig = window.matchMedia.bind(window);
      window.__nveCanvasOrigMatchMedia = orig;
      window.__nveCanvasCapturedMqls = [];
      window.matchMedia = (q) => {
        const mql = orig(q);
        if (typeof q === 'string' && q.includes('dppx')) {
          window.__nveCanvasCapturedMqls.push({ query: q, mql });
        }
        return mql;
      };
    })()`
  );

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
    if (!at15.counts || at15.counts[0] < 1 || at15.counts[1] < 1 || at15.counts[2] < 1) {
      throw new Error(`[CanvasDPR] Expected active canvas DPR watcher at 1.5x: ${JSON.stringify(at15.counts)}`);
    }
    if (capturePng && qaDir) {
      await capturePng(cdp, qaDir, "canvas-dpr-1.5x");
    }

    // Part A: Pure `matchMedia("(resolution: <dpr>dppx)")` change WITHOUT any `resize` event!
    // Exercises 1.5x -> 2.0x -> 2.5x re-arming, stale MQL detachment, live backing-store rescale,
    // and non-blank repaint strictly via `onDprMqlChange` (`counts[3]` increments +2, 0 resizes).
    const mqlResult = await evalJs(
      cdp,
      `(() => {
        const mod = window.__nveWasmMod;
        const captured = window.__nveCanvasCapturedMqls || [];
        const origDprDesc = Object.getOwnPropertyDescriptor(window, 'devicePixelRatio');
        const setDpr = (v) => Object.defineProperty(window, 'devicePixelRatio', { configurable: true, get: () => v });
        let resizeEvents = 0;
        const onWinResize = () => { resizeEvents += 1; };
        window.addEventListener('resize', onWinResize);
        const measure = () => {
          const c = document.querySelector('canvas[data-testid="metrics-sparkline-canvas"]');
          const r = c.getBoundingClientRect();
          const img = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
          let nonTransparent = 0;
          const colors = new Set();
          for (let i = 0; i < img.length; i += 4) {
            if (img[i + 3] > 0) {
              nonTransparent++;
              if (colors.size < 16) colors.add((img[i] << 16) | (img[i + 1] << 8) | img[i + 2]);
            }
          }
          return { width: c.width, height: c.height, cssW: r.width, cssH: r.height, nonTransparent, distinctColors: colors.size };
        };
        try {
          const startFires = mod.canvas_dpr_watcher_counts()[3];
          const m0 = captured[0];
          if (!m0) return { error: 'no dppx MQL captured on Metrics mount' };

          // 1.5x -> 2.0x via MediaQueryListEvent('change') with ZERO resize event.
          setDpr(2.0);
          m0.mql.dispatchEvent(new MediaQueryListEvent('change', { matches: false, media: m0.query }));
          const fires1 = mod.canvas_dpr_watcher_counts()[3] - startFires;
          const snap20 = measure();
          const m1 = captured[captured.length - 1];

          // Re-firing stale m0 MUST NOT increment mql_fires (detached by armDpr).
          m0.mql.dispatchEvent(new MediaQueryListEvent('change', { matches: false, media: m0.query }));
          const firesAfterStale = mod.canvas_dpr_watcher_counts()[3] - startFires;

          // 2.0x -> 2.5x via freshly re-armed m1 with ZERO resize event.
          setDpr(2.5);
          m1.mql.dispatchEvent(new MediaQueryListEvent('change', { matches: false, media: m1.query }));
          const fires2 = mod.canvas_dpr_watcher_counts()[3] - startFires;
          const snap25 = measure();
          const m2 = captured[captured.length - 1];

          // Restore 1.5x cleanly before CDP override step.
          if (origDprDesc) {
            Object.defineProperty(window, 'devicePixelRatio', origDprDesc);
          } else {
            delete window.devicePixelRatio;
          }
          m2.mql.dispatchEvent(new MediaQueryListEvent('change', { matches: false, media: m2.query }));
          const fires3 = mod.canvas_dpr_watcher_counts()[3] - startFires;
          const m3 = captured[captured.length - 1];

          return {
            resizeEvents,
            q0: m0.query,
            q1: m1?.query || null,
            q2: m2?.query || null,
            q3: m3?.query || null,
            fires1,
            firesAfterStale,
            fires2,
            fires3,
            snap20,
            snap25,
          };
        } finally {
          window.removeEventListener('resize', onWinResize);
          if (origDprDesc) {
            Object.defineProperty(window, 'devicePixelRatio', origDprDesc);
          } else {
            delete window.devicePixelRatio;
          }
        }
      })()`
    );
    if (
      mqlResult.error ||
      mqlResult.resizeEvents !== 0 ||
      mqlResult.q0 !== "(resolution: 1.5dppx)" ||
      mqlResult.q1 !== "(resolution: 2dppx)" ||
      mqlResult.q2 !== "(resolution: 2.5dppx)" ||
      mqlResult.fires1 !== 1 ||
      mqlResult.firesAfterStale !== 1 ||
      mqlResult.fires2 !== 2 ||
      mqlResult.fires3 !== 3 ||
      Math.abs(mqlResult.snap20.width - Math.round(mqlResult.snap20.cssW * 2.0)) > 4 ||
      !(mqlResult.snap20.nonTransparent > 100 && mqlResult.snap20.distinctColors >= 2) ||
      Math.abs(mqlResult.snap25.width - Math.round(mqlResult.snap25.cssW * 2.5)) > 4 ||
      !(mqlResult.snap25.nonTransparent > 100 && mqlResult.snap25.distinctColors >= 2)
    ) {
      throw new Error(`[CanvasDPR] Pure matchMedia DPR re-arming/repaint failed: ${JSON.stringify(mqlResult)}`);
    }

    // Part B: Real CDP Emulation.setDeviceMetricsOverride 1.5x -> 2.0x (`resize` fallback path).
    await cdp.send("Emulation.setDeviceMetricsOverride", {
      width: 1280,
      height: 841,
      deviceScaleFactor: 2.0,
      mobile: false,
    });
    await waitForCondition(
      cdp,
      "Studio Metrics <canvas> backing store rescaled live from 1.5x to 2.0x via CDP override",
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

    // Part C: Navigate away from Metrics to unmount `<canvas>` -> zero leaked DPR watchers and
    // final MQL listener detached.
    await clickElement(cdp, `document.querySelector('[data-testid="nav-board"]')`, "nav-board");
    await waitForCondition(
      cdp,
      "Studio Metrics <canvas> unmounted on navigation to Board",
      () => !document.querySelector('canvas[data-testid="metrics-sparkline-canvas"]')
    );
    const afterUnmount = await evalJs(
      cdp,
      `(() => {
        const mod = window.__nveWasmMod;
        const countsBefore = Array.from(mod.canvas_dpr_watcher_counts());
        const captured = window.__nveCanvasCapturedMqls || [];
        const last = captured[captured.length - 1];
        if (last) {
          last.mql.dispatchEvent(new MediaQueryListEvent('change', { matches: false, media: last.query }));
        }
        const countsAfter = Array.from(mod.canvas_dpr_watcher_counts());
        return { countsBefore, countsAfter };
      })()`
    );
    if (
      afterUnmount.countsBefore[0] !== 0 ||
      afterUnmount.countsBefore[1] !== 0 ||
      afterUnmount.countsBefore[2] !== 0 ||
      afterUnmount.countsAfter[3] !== afterUnmount.countsBefore[3]
    ) {
      throw new Error(
        `[CanvasDPR] Leaked canvas DPR watchers or attached MQL after unmount: ${JSON.stringify(afterUnmount)}`
      );
    }

    console.log(
      `    PASS Studio <canvas> live DPR (MQL 0-resize 1.5x->2.0x->2.5x fires=+${mqlResult.fires2}, CDP 1.5x ${at15.width}x${at15.height}px -> 2.0x ${at20.width}x${at20.height}px, 0 leaked watchers & detached MQL on unmount)`
    );
  } finally {
    await evalJs(
      cdp,
      `(() => {
        if (window.__nveCanvasOrigMatchMedia) {
          window.matchMedia = window.__nveCanvasOrigMatchMedia;
          delete window.__nveCanvasOrigMatchMedia;
          delete window.__nveCanvasCapturedMqls;
        }
      })()`
    );
    await cdp.send("Emulation.clearDeviceMetricsOverride");
  }
}
