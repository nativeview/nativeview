/**
 * Live Chrome CDP E2E + Desktop (1280x840) / Mobile (390x844) visual QA suite for the
 * Web ShadowRoot Visual Layout & Recomposition Overlay Inspector (`KitchenSinkApp`).
 *
 * Verifies:
 * 1. Zero ShadowRoot/DOM host when disabled; clicking Kitchen Sink's Inspector toggle button
 *    (`SERVICE_WINDOW::METHOD_WINDOW_SET_INSPECTOR`) mounts `<div data-nv-inspector-host>` as a
 *    direct child of `document.body` (strictly outside `#app` / `mount_root`) with **0 NodeStore
 *    node delta** and open `shadowRoot`.
 * 2. `F12` toggles inspector OFF (immediately removing host from DOM) and back ON.
 * 3. Live hover box-model bands (`margin`/`border`/`padding`/`content`) match
 *    `getBoundingClientRect()` + `getComputedStyle()` within `0.5 px`, and tooltip stays in bounds.
 * 4. Unified DevTools `PICKER_MODE`: clicking `ks-counter-inc` intercepts the click (counter stays
 *    `Count: 0`), pins `ks-counter-inc` (`data-test-id === "ks-counter-inc"`), exits `PICKER_MODE`,
 *    remains pinned when moving the pointer away, and unpins on `Escape` while keeping Box-model
 *    and Paint-flashes active.
 * 5. Real reactive update (`ks-counter-inc`) spawns visible paint-flashes in the ShadowRoot pool
 *    that smoothly decay back to `data-active-flashes === "0"`.
 * 6. Mobile `390x844` responsive HUD pill and tooltip fit within viewport with zero overlap and
 *    zero horizontal overflow; HUD Close (`×`) immediately removes `[data-nv-inspector-host]`
 *    from `document.body` and resets `inspector_flags()` to `0`.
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
  qaDir = process.env.NV_INSPECTOR_QA_DIR || process.env.NV_KS_QA_DIR || "",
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
      hasHost: Boolean(document.querySelector('[data-nv-inspector-host]')),
      flags: window.__nvController.inspector_flags(),
      nodeCount: window.__nvController.node_count(),
      appChildren: document.getElementById('app')?.children.length ?? 0,
    }))()`
  );
  if (before.hasHost || before.flags !== 0) {
    throw new Error(`Expected inspector disabled before toggle, got ${JSON.stringify(before)}`);
  }

  // 2. Toggle ON via Kitchen Sink Workbench popover switch (SERVICE_WINDOW::METHOD_WINDOW_SET_INSPECTOR).
  await clickElement(cdp, findByTestId("ks-workbench-toggle"), "Open Workbench popover for Inspector toggle");
  await waitForCondition(
    cdp,
    "Workbench popover open",
    () => Boolean(document.querySelector('[data-testid="ks-workbench-panel"]'))
  );
  await clickElement(cdp, findByTestId("ks-inspector-toggle"), "Toggle Inspector ON from Kitchen Sink Workbench");
  await waitForCondition(
    cdp,
    "Inspector ShadowRoot mounted outside #app with non-zero flags",
    () => {
      const host = document.querySelector("body > [data-nv-inspector-host]");
      return Boolean(host && host.shadowRoot && window.__nvController.inspector_flags() !== 0);
    }
  );

  const isolation = await evalJs(
    cdp,
    `(() => {
      const host = document.querySelector('body > [data-nv-inspector-host]');
      const app = document.getElementById('app');
      const hud = host?.shadowRoot?.querySelector('[data-role="hud"]');
      const hr = hud?.getBoundingClientRect();
      return {
        parentIsBody: host?.parentElement === document.body,
        outsideApp: Boolean(host && app && !app.contains(host)),
        hasShadow: Boolean(host?.shadowRoot),
        flags: window.__nvController.inspector_flags(),
        nodeCount: window.__nvController.node_count(),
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
    () => window.__nvController.inspector_flags() === 0 && !document.querySelector("[data-nv-inspector-host]")
  );
  await pressKey(cdp, { key: "F12", code: "F12", windowsVirtualKeyCode: 123 });
  await waitForCondition(
    cdp,
    "F12 toggled inspector back ON",
    () =>
      window.__nvController.inspector_flags() !== 0 &&
      Boolean(document.querySelector("body > [data-nv-inspector-host]")?.shadowRoot)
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
      const box = document.querySelector("[data-nv-inspector-host]")?.shadowRoot?.querySelector('[data-role="box-model"]');
      return Boolean(box && box.getAttribute("data-border-rect"));
    }
  );

  const parity = await evalJs(
    cdp,
    `(() => {
      const sr = document.querySelector('[data-nv-inspector-host]').shadowRoot;
      const box = sr.querySelector('[data-role="box-model"]');
      const tip = sr.querySelector('[data-role="tooltip"]');
      const nid = box.getAttribute('data-node-id');
      const el = document.querySelector('#app [data-nv-id="' + nid + '"]');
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

  // 4b. P2-A: HUD "SC" toggle OFF -> ON restores badges immediately, and scrolling repositions them.
  const scToggle = await evalJs(
    cdp,
    `(() => {
      const sr = document.querySelector('[data-nv-inspector-host]').shadowRoot;
      const scBtn = sr.querySelector('button[data-flag="sc"]');
      const activeCount = () => sr.querySelectorAll('[data-role="sc-layer"] [data-active="1"]').length;
      const initialCount = activeCount();
      scBtn.click(); // OFF
      const offCount = activeCount();
      scBtn.click(); // ON (no store commit!)
      const onCount = activeCount();
      return { initialCount, offCount, onCount };
    })()`
  );
  if (scToggle.initialCount < 1 || scToggle.offCount !== 0 || scToggle.onCount < 1) {
    throw new Error(`Inspector HUD SC toggle check failed: ${JSON.stringify(scToggle)}`);
  }
  // Temporarily shrink viewport height so the Overview pane overflows and scrolls, exercising
  // both resize and capture-phase scroll repositioning on active SC badges.
  await setViewport(cdp, 1280, 560, false);
  const scScroll = await evalJs(
    cdp,
    `(async () => {
      const sr = document.querySelector('[data-nv-inspector-host]').shadowRoot;
      const activeChips = () => Array.from(sr.querySelectorAll('[data-role="sc-layer"] [data-active="1"]'));
      const disabledBtn = Array.from(document.querySelectorAll('#app button')).find((b) => b.disabled);
      let scroller = disabledBtn?.parentElement || null;
      while (scroller && scroller !== document.documentElement) {
        const ov = getComputedStyle(scroller).overflowY;
        if ((ov === 'auto' || ov === 'scroll') && scroller.scrollHeight > scroller.clientHeight + 20) {
          break;
        }
        scroller = scroller.parentElement;
      }
      if (!scroller || scroller.scrollHeight <= scroller.clientHeight + 20) {
        scroller = document.scrollingElement;
      }
      const beforeChips = activeChips();
      const beforeTop = beforeChips[0] ? parseFloat(beforeChips[0].style.top) : NaN;
      const prevScrollTop = scroller ? scroller.scrollTop : 0;
      let deltaScroll = 0;
      let afterTop = beforeTop;
      if (scroller && scroller.scrollHeight > scroller.clientHeight + 20) {
        const targetScroll = prevScrollTop > 40 ? prevScrollTop - 40 : prevScrollTop + 40;
        scroller.scrollTop = targetScroll;
        deltaScroll = scroller.scrollTop - prevScrollTop;
        await new Promise((r) => setTimeout(r, 80));
        const moved = activeChips();
        afterTop = moved[0] ? parseFloat(moved[0].style.top) : NaN;
        scroller.scrollTop = prevScrollTop;
        await new Promise((r) => setTimeout(r, 40));
      }
      return { beforeCount: beforeChips.length, deltaScroll, beforeTop, afterTop };
    })()`
  );
  await setViewport(cdp, 1280, 840, false);
  if (
    scScroll.beforeCount < 1 ||
    scScroll.deltaScroll === 0 ||
    Math.abs((scScroll.afterTop - scScroll.beforeTop) + scScroll.deltaScroll) > 3
  ) {
    throw new Error(`Inspector SC scroll reposition check failed: ${JSON.stringify(scScroll)}`);
  }

  // 4c. P2-B: Synthetic `.click()` (clientX=0, clientY=0, detail=0) in PICKER_MODE MUST be
  //     intercepted via target fallback without incrementing the counter, pinning the button.
  const synthClick = await evalJs(
    cdp,
    `(() => {
      const btn = document.querySelector('[data-testid="ks-counter-inc"]');
      btn.click();
      const sr = document.querySelector('[data-nv-inspector-host]').shadowRoot;
      const counterText = document.querySelector('[data-testid="ks-counter-value"]')?.textContent || '';
      const pinnedTid = sr.querySelector('[data-role="box-model"]')?.getAttribute('data-test-id') || '';
      const flagsAfter = window.__nvController.inspector_flags();
      // Re-enter PICKER_MODE via HUD button for the real pointer-click verification below.
      sr.querySelector('button[data-flag="pick"]').click();
      const flagsReentered = window.__nvController.inspector_flags();
      return { counterText, pinnedTid, flagsAfter, flagsReentered };
    })()`
  );
  if (
    !synthClick.counterText.includes("Count: 0") ||
    synthClick.pinnedTid !== "ks-counter-inc" ||
    (synthClick.flagsAfter & 16) !== 0 ||
    (synthClick.flagsReentered & 16) === 0
  ) {
    throw new Error(`PICKER_MODE synthetic .click() interception failed: ${JSON.stringify(synthClick)}`);
  }

  // 5. DevTools PICKER_MODE semantics: clicking ks-counter-inc button edge pins ks-counter-inc,
  //    exits PICKER_MODE, does NOT increment counter, and stays pinned across subsequent mouse moves!
  const incPt = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="ks-counter-inc"]');
      el.scrollIntoView({ block: 'center' });
      const r = el.getBoundingClientRect();
      // Target the button's left padding edge (inside button, outside inner text span) so
      // elementFromPoint hits ks-counter-inc directly.
      return { x: r.left + 4, y: r.top + r.height / 2, cx: r.left + r.width / 2, cy: r.top + r.height / 2 };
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
      pinnedTid: document.querySelector('[data-nv-inspector-host]')?.shadowRoot?.querySelector('[data-role="box-model"]')?.getAttribute('data-test-id') || '',
      flags: window.__nvController.inspector_flags(),
    }))()`
  );
  if (
    !afterPickerClick.counterText.includes("Count: 0") ||
    afterPickerClick.pinnedTid !== "ks-counter-inc" ||
    (afterPickerClick.flags & 16) !== 0
  ) {
    throw new Error(`PICKER_MODE click-to-pin / exit / isolation failed: ${JSON.stringify(afterPickerClick)}`);
  }

  // Move mouse away -> pinned element MUST remain pinned!
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: cardPt.x, y: cardPt.y, button: "none" });
  await new Promise((r) => setTimeout(r, 60));
  const afterMoveAway = await evalJs(
    cdp,
    `document.querySelector('[data-nv-inspector-host]')?.shadowRoot?.querySelector('[data-role="box-model"]')?.getAttribute('data-test-id') || ''`
  );
  if (afterMoveAway !== "ks-counter-inc") {
    throw new Error(`Moving pointer away unpinned element: expected ks-counter-inc, got ${JSON.stringify(afterMoveAway)}`);
  }

  // 6. Real click on ks-counter-inc (PICKER_MODE already exited) -> increments to Count: 1
  //    AND triggers paint-flashes -> decays cleanly back to 0!
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: incPt.cx, y: incPt.cy, button: "left", clickCount: 1 });
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: incPt.cx, y: incPt.cy, button: "left", clickCount: 1 });
  await waitForCondition(
    cdp,
    "Counter incremented and paint-flash activated",
    () => {
      const cnt = document.querySelector('[data-testid="ks-counter-value"]')?.textContent || "";
      const host = document.querySelector("[data-nv-inspector-host]");
      return cnt.includes("Count: 1") && Number(host?.getAttribute("data-active-flashes") || "0") > 0;
    }
  );
  // Capture Desktop QA screenshot while pinned box-model + live paint-flash + SC + HUD are visible.
  await capturePng(cdp, qaDir, "desktop-1280x840-inspector");

  // Flashes MUST cleanly decay back to 0 active slots.
  await waitForCondition(
    cdp,
    "Paint-flashes decayed cleanly back to 0 active flashes",
    () => document.querySelector("[data-nv-inspector-host]")?.getAttribute("data-active-flashes") === "0",
    3000
  );

  // Escape unpins the pinned element while keeping Box-model and Paint-flashes active.
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(
    cdp,
    "Escape unpinned element while keeping inspector active",
    () => {
      const box = document.querySelector("[data-nv-inspector-host]")?.shadowRoot?.querySelector('[data-role="box-model"]');
      const f = window.__nvController.inspector_flags();
      return !box?.getAttribute("data-border-rect") && (f & 1) !== 0 && (f & 2) !== 0;
    }
  );

  // 7. Mobile (390x844) QA: re-enable Pick, hover card, verify HUD + tooltip fit with zero overlap.
  await setViewport(cdp, 390, 844, true);
  await evalJs(
    cdp,
    `(() => {
      const btn = document.querySelector('[data-nv-inspector-host]')?.shadowRoot?.querySelector('button[data-flag="pick"]');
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
      const sr = document.querySelector('[data-nv-inspector-host]').shadowRoot;
      const hud = sr.querySelector('[data-role="hud"]').getBoundingClientRect();
      const tip = sr.querySelector('[data-role="tooltip"]').getBoundingClientRect();
      return {
        sw: document.documentElement.scrollWidth,
        iw: window.innerWidth,
        hudLeft: hud.left,
        hudRight: hud.right,
        hudTop: hud.top,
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
    mobileCheck.tipRight > 391 ||
    mobileCheck.tipBottom > mobileCheck.hudTop + 1
  ) {
    throw new Error(`Mobile Inspector layout/overflow/HUD-overlap check failed: ${JSON.stringify(mobileCheck)}`);
  }
  await capturePng(cdp, qaDir, "mobile-390x844-inspector");

  // 8. P1-B: Close Inspector via HUD × button -> immediately removes host, AND synchronous
  //    re-enable BEFORE the deferred `on_close` microtask runs MUST attach a live connected host
  //    that survives the microtask flush; closing that second host removes it cleanly.
  const reenableCheck = await evalJs(
    cdp,
    `(async () => {
      const host1 = document.querySelector('body > [data-nv-inspector-host]');
      host1.shadowRoot.querySelector('button[data-flag="close"]').click();
      const removedImmediately = !document.querySelector('[data-nv-inspector-host]');
      const flagsAfterClose = window.__nvController.inspector_flags();
      // Re-enable synchronously in the SAME JS turn (before on_close microtask executes).
      const flagsAfterReenable = window.__nvController.set_inspector_flags(0x1f);
      const host2 = document.querySelector('body > [data-nv-inspector-host]');
      const connectedImmediate = Boolean(host2 && host2.isConnected && host2 !== host1 && host2.shadowRoot);
      // Let microtasks & timers flush; stale on_close microtask MUST NOT tear down host2.
      await new Promise((r) => setTimeout(r, 40));
      const host2AfterTick = document.querySelector('body > [data-nv-inspector-host]');
      const survivedMicrotask = Boolean(host2AfterTick && host2AfterTick === host2 && host2AfterTick.isConnected);
      const flagsAfterTick = window.__nvController.inspector_flags();
      // Now close host2 normally via HUD × and verify clean teardown.
      host2AfterTick?.shadowRoot?.querySelector('button[data-flag="close"]')?.click();
      await new Promise((r) => setTimeout(r, 30));
      const hostAfterFinalClose = Boolean(document.querySelector('[data-nv-inspector-host]'));
      const flagsAfterFinalClose = window.__nvController.inspector_flags();
      return {
        removedImmediately,
        flagsAfterClose,
        flagsAfterReenable,
        connectedImmediate,
        survivedMicrotask,
        flagsAfterTick,
        hostAfterFinalClose,
        flagsAfterFinalClose,
      };
    })()`
  );
  if (
    !reenableCheck.removedImmediately ||
    reenableCheck.flagsAfterClose !== 0 ||
    reenableCheck.flagsAfterReenable !== 0x1f ||
    !reenableCheck.connectedImmediate ||
    !reenableCheck.survivedMicrotask ||
    reenableCheck.flagsAfterTick !== 0x1f ||
    reenableCheck.hostAfterFinalClose ||
    reenableCheck.flagsAfterFinalClose !== 0
  ) {
    throw new Error(`HUD × close + immediate re-enable check failed: ${JSON.stringify(reenableCheck)}`);
  }

  await setViewport(cdp, 1280, 840, false);
  await clickElement(cdp, findByTestId("ks-counter-reset"), "Reset counter after Inspector E2E");
  await waitForCondition(
    cdp,
    "Counter restored to Count: 0",
    () => (document.querySelector('[data-testid="ks-counter-value"]')?.textContent || "").includes("Count: 0")
  );
}
