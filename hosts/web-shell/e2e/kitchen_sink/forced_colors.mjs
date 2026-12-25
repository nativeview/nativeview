/**
 * Live Chrome CDP E2E suite: Windows Forced Colors (`Emulation.setEmulatedMedia({ features:
 * [{ name: 'forced-colors', value: 'active' }] })`) WITHOUT `prefers-contrast: more`.
 * - Proves the system-env web host detects `(forced-colors: active)` and delivers `ContrastLevel::High`.
 * - Proves Ghost button, Switch thumb (`borderWidth >= 2px`), Input (normal & `aria-invalid="true"`
 *   dashed `2px`), Checkbox, Dialog, Tooltip, Tabs, and the open Dropdown menu + menuitems keep
 *   visible borders/outlines, `:focus-visible` renders a `>= 2px solid` outline, disabled controls
 *   enforce `opacity == 1`, and disabled `GrayText` beats checked/selected/invalid state highlights
 *   in the real Blink cascade.
 * - Proves toggling `forced-colors` causes ZERO layout geometry jump (`<= 0.5px`) on Ghost buttons
 *   and Tooltip.
 * - Captures optional QA screenshots for visual inspection.
 */

import { runForcedColorsDialsSuite } from "./forced_colors_dials.mjs";

/**
 * Hovers the Kitchen Sink Tooltip trigger with a real CDP pointer move (its child is a plain,
 * non-focusable view, so focus cannot open it), waits until the bubble is open AND its anchored
 * geometry is settled (identical rect over 5 consecutive animation frames, so the async anchor
 * positioning pass has applied `max-width`/`left`/`top`), measures it, then moves the pointer
 * away and waits for close.
 */
async function measureOpenTooltip({ cdp, evalJs, waitForCondition }, label) {
  const center = await evalJs(
    cdp,
    `(() => {
      const t = document.querySelector('[data-testid="ks-tooltip-trigger"]');
      t.scrollIntoView({ block: 'center' });
      const r = t.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    })()`
  );
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: center.x, y: center.y, button: "none" });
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
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1, y: 1, button: "none" });
  await waitForCondition(
    cdp,
    `Tooltip bubble closed after pointer leave (${label})`,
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
    // Wait for `matchMedia('(forced-colors: active)')` to deliver ContrastLevel::High to the app.
    await waitForCondition(
      cdp,
      "matchMedia(forced-colors: active) active in page",
      () => window.matchMedia("(forced-colors: active)").matches === true
    );
    const hasContrastProbe = await evalJs(
      cdp,
      `typeof window.__nvWasmMod?.host_services_delivered_theme === 'function'`
    );
    if (hasContrastProbe) {
      await waitForCondition(
        cdp,
        "surface 1 delivered contrast High on forced-colors:active alone",
        () => window.__nvWasmMod.host_services_delivered_theme(1)[2] === 1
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
        // Visual part = first child with its own child (skips e.g. a leading FormHiddenField).
        const visualChild = (el) => [...(el?.children ?? [])].find((c) => c.firstElementChild);
        const track = visualChild(sw);
        const thumb = track?.firstElementChild;
        const cbBox = visualChild(cb);
        const ecs = getComputedStyle(email);
        const ocs = getComputedStyle(otp);
        const tcs = getComputedStyle(track);
        const thcs = getComputedStyle(thumb);
        const cbcs = getComputedStyle(cbBox);

        // Verify Tier-2 disabled GrayText beats checked, selected, and invalid in live Blink cascade.
        const probe = document.createElement('div');
        probe.style.cssText = 'position:fixed;left:-9999px;top:0;';
        probe.innerHTML = [
          '<button class="nv" disabled id="p-dis-btn">D</button>',
          '<button class="nv" disabled><svg class="nv" id="p-dis-btn-svg" viewBox="0 0 10 10"><path d="M0 0h10"/></svg></button>',
          '<div class="nv" aria-disabled="true"><svg class="nv" id="p-dis-aria-svg" viewBox="0 0 10 10"><path d="M0 0h10"/></svg></div>',
          '<a class="nv" href="#x"><svg class="nv" id="p-link-svg" viewBox="0 0 10 10"><path d="M0 0h10"/></svg></a>',
          '<div class="nv" role="switch" aria-checked="true"><div class="nv" id="p-en-sw" style="border:1px solid transparent"></div></div>',
          '<div class="nv" role="switch" aria-checked="true" aria-disabled="true"><div class="nv" id="p-dis-sw" style="border:1px solid transparent"></div></div>',
          '<button class="nv" role="tab" aria-selected="true" id="p-en-tab">T</button>',
          '<button class="nv" role="tab" aria-selected="true" aria-disabled="true" id="p-dis-tab">T</button>',
          '<input class="nv" aria-invalid="true" id="p-en-inv">',
          '<input class="nv" aria-invalid="true" disabled id="p-dis-inv">',
        ].join('');
        document.body.appendChild(probe);
        let cascade = null;
        try {
          const gray = getComputedStyle(probe.querySelector('#p-dis-btn')).borderTopColor;
          const disBtnSvg = getComputedStyle(probe.querySelector('#p-dis-btn-svg')).color;
          const disAriaSvg = getComputedStyle(probe.querySelector('#p-dis-aria-svg')).color;
          const linkSvg = getComputedStyle(probe.querySelector('#p-link-svg')).color;
          const enSw = getComputedStyle(probe.querySelector('#p-en-sw')).borderTopColor;
          const disSw = getComputedStyle(probe.querySelector('#p-dis-sw')).borderTopColor;
          const enTab = getComputedStyle(probe.querySelector('#p-en-tab')).borderTopColor;
          const disTab = getComputedStyle(probe.querySelector('#p-dis-tab')).borderTopColor;
          const enInv = getComputedStyle(probe.querySelector('#p-en-inv')).borderTopColor;
          const disInv = getComputedStyle(probe.querySelector('#p-dis-inv')).borderTopColor;
          cascade = { gray, disBtnSvg, disAriaSvg, linkSvg, enSw, disSw, enTab, disTab, enInv, disInv };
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
      fcForms.cascade.disInv === fcForms.cascade.enInv ||
      fcForms.cascade.disBtnSvg !== fcForms.cascade.gray ||
      fcForms.cascade.disAriaSvg !== fcForms.cascade.gray ||
      fcForms.cascade.linkSvg === fcForms.cascade.gray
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
      () => Boolean(document.querySelector("dialog.nv[open]"))
    );
    const fcDialog = await evalJs(
      cdp,
      `(() => {
        const dlg = document.querySelector('dialog.nv[open]');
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
      () => !document.querySelector("dialog.nv[open]")
    );

    // Open DropdownMenu: the menu and EVERY menuitem must keep a painted forced-colors edge
    // (reserved border repainted with a system color), not just the highlighted item.
    await clickElement(cdp, `document.querySelector('[data-testid="ks-dropdown-trigger"]')`, "ks-dropdown-trigger");
    await waitForCondition(
      cdp,
      "DropdownMenu open under forced-colors",
      () => document.querySelectorAll('[data-testid="ks-dropdown-menu"] [role="menuitem"]').length >= 2
    );
    const fcMenu = await evalJs(
      cdp,
      `(() => {
        const edge = (el) => {
          const cs = getComputedStyle(el);
          return { w: parseFloat(cs.borderTopWidth) || 0, style: cs.borderTopStyle, color: cs.borderTopColor };
        };
        const menu = document.querySelector('[data-testid="ks-dropdown-menu"]');
        const items = [...menu.querySelectorAll('[role="menuitem"]')].map((el) => ({ id: el.dataset.testid, ...edge(el) }));
        return { menu: edge(menu), items };
      })()`
    );
    const missingEdge = (e) => e.w < 0.9 || e.style !== "solid" || /rgba\(0, 0, 0, 0\)|transparent/.test(e.color);
    if (missingEdge(fcMenu.menu) || fcMenu.items.some(missingEdge)) {
      throw new Error(`[ForcedColors] Dropdown menu/menuitem edge missing: ${JSON.stringify(fcMenu)}`);
    }
    if (capturePng && qaDir) {
      await capturePng(cdp, qaDir, "forced-colors-04-dropdown");
    }
    await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await waitForCondition(
      cdp,
      "DropdownMenu closed after Escape",
      () => !document.querySelector('[data-testid="ks-dropdown-menu"] [role="menuitem"]')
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

    await runForcedColorsDialsSuite({ cdp, evalJs, waitForCondition, clickElement, pressKey, qaDir });

    console.log(
      `    PASS Forced Colors (contrast=High, Ghost 0-jump ${fcOverview.ghostW.toFixed(1)}x${fcOverview.ghostH.toFixed(1)}, Tooltip 0-jump ${fcTooltip.w.toFixed(1)}x${fcTooltip.h.toFixed(1)}, :focus-visible=${fcOverview.focusOutlineW}px, Tabs distinct Highlight, Switch thumb=${fcForms.switchThumbBorderW}px, invalid=${fcForms.invalidBorderW}px ${fcForms.invalidBorderStyle}, disabled GrayText + Dial/RotaryDial pixel contrast & shape ok)`
    );
  } finally {
    await cdp.send("Emulation.setEmulatedMedia", { features: [] });
  }
}
