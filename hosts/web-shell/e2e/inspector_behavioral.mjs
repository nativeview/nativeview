/**
 * Live Chrome CDP E2E + Desktop (1280x840) / Mobile (390x844) visual QA suite for the
 * Web ShadowRoot Visual Layout & Recomposition Overlay Inspector (`KitchenSinkApp`).
 *
 * Verifies:
 * 1. Zero ShadowRoot/DOM host when disabled; clicking Kitchen Sink's Inspector toggle button
 *    (`SERVICE_WINDOW::METHOD_WINDOW_SET_INSPECTOR`) mounts `<div data-nve-inspector-host>` as a
 *    direct child of `document.body` (strictly outside `#app` / `mount_root`) with **0 NodeStore
 *    node delta** and open `shadowRoot`.
 * 2. `F12` toggles inspector OFF and back ON.
 * 3. Live hover box-model bands (`margin`/`border`/`padding`/`content`) match
 *    `getBoundingClientRect()` + `getComputedStyle()` within `0.5 px`, and tooltip stays in bounds.
 * 4. `PICKER_MODE` intercepts clicks on app buttons (counter does NOT increment) and pins the
 *    element; `Escape` exits `PICKER_MODE` while keeping Box-model and Paint-flashes active.
 * 5. Real reactive update (`ks-counter-inc`) spawns visible paint-flashes in the ShadowRoot pool
 *    that smoothly decay back to `data-active-flashes === "0"`.
 * 6. Mobile `390x844` responsive HUD pill and tooltip fit within viewport with zero horizontal
 *    overflow; HUD Close (`×`) cleanly disables inspector.
 */

import fs from "node:fs";
import path from "node:path";

async function setViewport(cdp, width, height, mobile = false) {
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width,
    height,
    deviceScaleFactor: mobile ? 2 : 1,
    mobile,
  });
  await new Promise((r) => setTimeout(r, 120));
}

async function capturePng(cdp, dir, name) {
  if (!dir) return;
  fs.mkdirSync(dir, { recursive: true });
  await new Promise((r) => setTimeout(r, 80));
  const { data } = await cdp.send("Page.captureScreenshot", { format: "png" });
  fs.writeFileSync(path.join(dir, `${name}.png`), Buffer.from(data, "base64"));
}

export async function runInspectorBehavioralSuite({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  pressKey,
  qaDir = process.env.NVE_INSPECTOR_QA_DIR || process.env.NVE_KS_QA_DIR || "",
}) {
  const findByTestId = (tid) => `document.querySelector('#app [data-testid="${tid}"]')`;
  await setViewport(cdp, 1280, 840, false);

  // Ensure we start on Overview with a clean Counter: 0 baseline.
  await clickElement(cdp, findByTestId("ks-nav-overview"), "Navigate to Overview for Inspector E2E");
  await waitForCondition(cdp, "Overview section mounted", () => Boolean(document.querySelector('[data-testid="section-overview"]')));
  await clickElement(cdp, findByTestId("ks-counter-reset"), "Reset counter to 0 before Inspector E2E");
  await waitForCondition(
    cdp,
    "Counter reset to Count: 0",
    () => (document.querySelector('[data-testid="ks-counter-value"]')?.textContent || "").includes("Count: 0")
  );

  // 1. Disabled baseline: no ShadowRoot host in DOM, inspector_flags() === 0.
  const before = await evalJs(
    cdp,
    `(() => ({
      hasHost: Boolean(document.querySelector('[data-nve-inspector-host]')),
      flags: window.__nveController.inspector_flags(),
      nodeCount: window.__nveController.node_count(),
      appChildren: document.getElementById('app')?.children.length ?? 0,
    }))()`
  );
  if (before.hasHost || before.flags !== 0) {
    throw new Error(`Expected inspector disabled before toggle, got ${JSON.stringify(before)}`);
  }

  // 2. Toggle ON via Kitchen Sink topbar button (SERVICE_WINDOW::METHOD_WINDOW_SET_INSPECTOR).
  await clickElement(cdp, findByTestId("ks-inspector-toggle"), "Toggle Inspector ON from Kitchen Sink toolbar");
  await waitForCondition(
    cdp,
    "Inspector ShadowRoot mounted outside #app with non-zero flags",
    () => {
      const host = document.querySelector("body > [data-nve-inspector-host]");
      return Boolean(host && host.shadowRoot && window.__nveController.inspector_flags() !== 0);
    }
  );

  const isolation = await evalJs(
    cdp,
    `(() => {
      const host = document.querySelector('body > [data-nve-inspector-host]');
      const app = document.getElementById('app');
      const hud = host?.shadowRoot?.querySelector('[data-role="hud"]');
      const hr = hud?.getBoundingClientRect();
      return {
        parentIsBody: host?.parentElement === document.body,
        outsideApp: Boolean(host && app && !app.contains(host)),
        hasShadow: Boolean(host?.shadowRoot),
        flags: window.__nveController.inspector_flags(),
        nodeCount: window.__nveController.node_count(),
        appChildren: app?.children.length ?? 0,
        hudWidth: hr?.width ?? 0,
        hudInViewport: Boolean(hr && hr.left >= 0 && hr.top >= 0 && hr.right <= window.innerWidth + 1 && hr.bottom <= window.innerHeight + 1),
      };
    })()`
  );
  if (
    !isolation.parentIsBody ||
    !isolation.outsideApp ||
    !isolation.hasShadow ||
    isolation.nodeCount !== before.nodeCount ||
    isolation.appChildren !== before.appChildren ||
    isolation.hudWidth < 120 ||
    !isolation.hudInViewport
  ) {
    throw new Error(`Inspector ShadowRoot isolation / zero-NodeStore-delta check failed: ${JSON.stringify({ before, isolation })}`);
  }

  // 3. F12 keyboard shortcut toggles inspector OFF and back ON.
  await pressKey(cdp, { key: "F12", code: "F12", windowsVirtualKeyCode: 123 });
  await waitForCondition(
    cdp,
    "F12 toggled inspector OFF",
    () => window.__nveController.inspector_flags() === 0 && !document.querySelector("[data-nve-inspector-host]")
  );
  await pressKey(cdp, { key: "F12", code: "F12", windowsVirtualKeyCode: 123 });
  await waitForCondition(
    cdp,
    "F12 toggled inspector back ON",
    () =>
      window.__nveController.inspector_flags() !== 0 &&
      Boolean(document.querySelector("body > [data-nve-inspector-host]")?.shadowRoot)
  );

  // 4. Hover ks-counter-card padding edge -> verify box-model bands match getBoundingClientRect() + getComputedStyle() within 0.5px.
  const cardPt = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="ks-counter-card"]');
      el.scrollIntoView({ block: 'center' });
      const r = el.getBoundingClientRect();
      return { x: r.left + 8, y: r.top + 8 };
    })()`
  );
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: cardPt.x, y: cardPt.y, button: "none" });
  await waitForCondition(
    cdp,
    "Inspector box-model populated on card hover",
    () => {
      const box = document.querySelector("[data-nve-inspector-host]")?.shadowRoot?.querySelector('[data-role="box-model"]');
      return Boolean(box && box.getAttribute("data-border-rect"));
    }
  );

  const parity = await evalJs(
    cdp,
    `(() => {
      const sr = document.querySelector('[data-nve-inspector-host]').shadowRoot;
      const box = sr.querySelector('[data-role="box-model"]');
      const tip = sr.querySelector('[data-role="tooltip"]');
      const nid = box.getAttribute('data-node-id');
      const el = document.querySelector('#app [data-nve-id="' + nid + '"]');
      if (!el) return { missingEl: true, nid };
      const r = el.getBoundingClientRect();
      const cs = getComputedStyle(el);
      const px = (p) => parseFloat(cs.getPropertyValue(p)) || 0;
      const [mt, mr, mb, ml] = [px('margin-top'), px('margin-right'), px('margin-bottom'), px('margin-left')];
      const [bt, br, bb, bl] = [px('border-top-width'), px('border-right-width'), px('border-bottom-width'), px('border-left-width')];
      const [pt, pr, pb, pl] = [px('padding-top'), px('padding-right'), px('padding-bottom'), px('padding-left')];
      const parseRect = (attr) => (box.getAttribute(attr) || '').split(',').map(Number);
      const maxDiff = (a, b) => Math.max(...a.map((v, i) => Math.abs(v - b[i])));
      const expBorder = [r.left, r.top, r.width, r.height];
      const expMargin = [r.left - ml, r.top - mt, Math.max(0, r.width + ml + mr), Math.max(0, r.height + mt + mb)];
      const expPadding = [r.left + bl, r.top + bt, Math.max(0, r.width - bl - br), Math.max(0, r.height - bt - bb)];
      const expContent = [r.left + bl + pl, r.top + bt + pt, Math.max(0, r.width - bl - br - pl - pr), Math.max(0, r.height - bt - bb - pt - pb)];
      const tr = tip.getBoundingClientRect();
      return {
        nid,
        tid: box.getAttribute('data-test-id'),
        marginDiff: maxDiff(parseRect('data-margin-rect'), expMargin),
        borderDiff: maxDiff(parseRect('data-border-rect'), expBorder),
        paddingDiff: maxDiff(parseRect('data-padding-rect'), expPadding),
        contentDiff: maxDiff(parseRect('data-content-rect'), expContent),
        tipText: tip.textContent || '',
        tipVisible: getComputedStyle(tip).display !== 'none' && tr.width > 20,
        tipInViewport: tr.left >= -1 && tr.top >= -1 && tr.right <= window.innerWidth + 1 && tr.bottom <= window.innerHeight + 1,
      };
    })()`
  );
  if (
    parity.missingEl ||
    parity.marginDiff > 0.5 ||
    parity.borderDiff > 0.5 ||
    parity.paddingDiff > 0.5 ||
    parity.contentDiff > 0.5 ||
    !parity.tipVisible ||
    !parity.tipInViewport
  ) {
    throw new Error(`Inspector box-model geometry/tooltip parity failed: ${JSON.stringify(parity)}`);
  }

  // 5. PICKER_MODE click isolation: clicking ks-counter-inc pins it WITHOUT incrementing counter!
  const incPt = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="ks-counter-inc"]');
      el.scrollIntoView({ block: 'center' });
      const r = el.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    })()`
  );
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: incPt.x, y: incPt.y, button: "none" });
  await new Promise((r) => setTimeout(r, 40));
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: incPt.x, y: incPt.y, button: "left", clickCount: 1 });
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: incPt.x, y: incPt.y, button: "left", clickCount: 1 });
  await new Promise((r) => setTimeout(r, 120));
  const afterPickerClick = await evalJs(
    cdp,
    `(() => ({
      counterText: document.querySelector('[data-testid="ks-counter-value"]')?.textContent || '',
      pinnedTid: document.querySelector('[data-nve-inspector-host]')?.shadowRoot?.querySelector('[data-role="box-model"]')?.getAttribute('data-test-id') || '',
      flags: window.__nveController.inspector_flags(),
    }))()`
  );
  if (!afterPickerClick.counterText.includes("Count: 0")) {
    throw new Error(`PICKER_MODE click leaked into app counter button: ${JSON.stringify(afterPickerClick)}`);
  }

  // Press Escape -> exits PICKER_MODE (bit 16) while keeping Box-model (1) & Paint-flashes (2) ON.
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(
    cdp,
    "Escape exited PICKER_MODE while keeping Box-model and Paint-flashes active",
    () => {
      const f = window.__nveController.inspector_flags();
      return (f & 16) === 0 && (f & 1) !== 0 && (f & 2) !== 0;
    }
  );

  // 6. Real click on ks-counter-inc -> increments to Count: 1 AND triggers paint-flashes -> decays to 0!
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: incPt.x, y: incPt.y, button: "left", clickCount: 1 });
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: incPt.x, y: incPt.y, button: "left", clickCount: 1 });
  await waitForCondition(
    cdp,
    "Counter incremented and paint-flash activated",
    () => {
      const cnt = document.querySelector('[data-testid="ks-counter-value"]')?.textContent || "";
      const host = document.querySelector("[data-nve-inspector-host]");
      return cnt.includes("Count: 1") && Number(host?.getAttribute("data-active-flashes") || "0") > 0;
    }
  );
  // Capture Desktop QA screenshot while box-model + paint-flash + HUD are active.
  await capturePng(cdp, qaDir, "desktop-1280x840-inspector");

  // Flashes MUST cleanly decay back to 0 active slots.
  await waitForCondition(
    cdp,
    "Paint-flashes decayed cleanly back to 0 active flashes",
    () => document.querySelector("[data-nve-inspector-host]")?.getAttribute("data-active-flashes") === "0",
    3000
  );

  // 7. Mobile (390x844) QA: re-enable picker, hover card, verify HUD + tooltip fit and zero overflow.
  await setViewport(cdp, 390, 844, true);
  await evalJs(
    cdp,
    `(() => {
      const btn = document.querySelector('[data-nve-inspector-host]')?.shadowRoot?.querySelector('button[data-flag="pick"]');
      if (btn && btn.getAttribute('data-active') !== 'true') btn.click();
      const card = document.querySelector('[data-testid="ks-counter-card"]');
      card?.scrollIntoView({ block: 'center' });
      return true;
    })()`
  );
  const mobileCardPt = await evalJs(
    cdp,
    `(() => {
      const r = document.querySelector('[data-testid="ks-counter-card"]').getBoundingClientRect();
      return { x: r.left + 8, y: r.top + 8 };
    })()`
  );
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: mobileCardPt.x, y: mobileCardPt.y, button: "none" });
  await new Promise((r) => setTimeout(r, 80));
  const mobileCheck = await evalJs(
    cdp,
    `(() => {
      const sr = document.querySelector('[data-nve-inspector-host]').shadowRoot;
      const hud = sr.querySelector('[data-role="hud"]').getBoundingClientRect();
      const tip = sr.querySelector('[data-role="tooltip"]').getBoundingClientRect();
      return {
        sw: document.documentElement.scrollWidth,
        iw: window.innerWidth,
        hudLeft: hud.left,
        hudRight: hud.right,
        hudBottom: hud.bottom,
        tipLeft: tip.left,
        tipRight: tip.right,
        tipTop: tip.top,
        tipBottom: tip.bottom,
      };
    })()`
  );
  if (
    mobileCheck.sw > mobileCheck.iw + 2 ||
    mobileCheck.hudLeft < -1 ||
    mobileCheck.hudRight > 391 ||
    mobileCheck.hudBottom > 845 ||
    mobileCheck.tipLeft < -1 ||
    mobileCheck.tipRight > 391
  ) {
    throw new Error(`Mobile Inspector layout/overflow check failed: ${JSON.stringify(mobileCheck)}`);
  }
  await capturePng(cdp, qaDir, "mobile-390x844-inspector");

  // 8. Close Inspector via HUD × button -> flags return to 0, reset counter, restore Desktop viewport.
  await evalJs(
    cdp,
    `(() => {
      const closeBtn = document.querySelector('[data-nve-inspector-host]')?.shadowRoot?.querySelector('button[data-flag="close"]');
      closeBtn?.click();
      return true;
    })()`
  );
  await waitForCondition(
    cdp,
    "HUD close button disabled inspector",
    () => window.__nveController.inspector_flags() === 0
  );

  await setViewport(cdp, 1280, 840, false);
  await clickElement(cdp, findByTestId("ks-counter-reset"), "Reset counter after Inspector E2E");
  await waitForCondition(
    cdp,
    "Counter restored to Count: 0",
    () => (document.querySelector('[data-testid="ks-counter-value"]')?.textContent || "").includes("Count: 0")
  );
}
