/**
 * Deep Dynamic Type (100%–300%) & Adaptive Reflow Chrome CDP behavioral + screenshot QA suite
 * for `KitchenSinkApp`.
 *
 * Verifies:
 * 1. Interactive 100% -> 150% -> 200% -> 300% switcher via `TraitScope::<TextScale>` on Desktop
 *    (1280x840) and Mobile (390x844): monotonic font-size growth, zero double-scaling, zero
 *    horizontal page/scroller overflow, zero vertical text clipping on visible controls, and
 *    `ScaledRow` switching from horizontal inline at 100% to vertical column stacking at >= 150%.
 * 2. Real browser Dynamic Type via CDP `Page.setFontSizes({ fontSizes: { standard: 32 } })`
 *    while injecting `html { font-size: 62.5% !important; }` to prove the hidden `all:initial;
 *    font-size:medium; width:1em` DOM probe + `ResizeObserver` emits `EVENT_THEME_CHANGED`
 *    with exact 200% scaling (zero double-scaling, immune to 62.5% CSS root resets).
 */

async function auditLayoutHealth(evalJs, cdp, sectionTid, label) {
  const health = await evalJs(
    cdp,
    `(() => {
      const root = document.querySelector('[data-testid="kitchen-sink-root"]');
      const mainScroll = document.querySelector('[data-testid="ks-main-scroll"]');
      const sec = document.querySelector('[data-testid="${sectionTid}"]');
      if (!root || !sec) return { ok: false, reason: 'missing root or section ${sectionTid}' };

      const docSw = document.documentElement.scrollWidth;
      const iw = window.innerWidth;
      const rootSw = root.scrollWidth;
      const rootCw = root.clientWidth;
      const mainSw = mainScroll ? mainScroll.scrollWidth : 0;
      const mainCw = mainScroll ? mainScroll.clientWidth : 0;

      // Check every visible interactive control (button, input, tab, badge) inside the active section
      // for zero vertical clipping regardless of overflowY, plus pairwise sibling overlaps.
      const clipped = [];
      const overlaps = [];
      const controls = sec.querySelectorAll('button, [role="button"], [role="tab"], input, textarea, [data-testid^="ks-"]');
      for (const el of controls) {
        const r = el.getBoundingClientRect();
        if (r.width === 0 && r.height === 0) continue;
        const cs = getComputedStyle(el);
        if (cs.display === 'none' || cs.visibility === 'hidden') continue;
        // Skip explicitly scrollable containers (textarea, virtual list, overflow:auto/scroll)
        if (el.tagName === 'TEXTAREA' || cs.overflowY === 'auto' || cs.overflowY === 'scroll') continue;
        if (el.getAttribute('data-testid') === 'ks-virtual-list' || el.closest('[data-testid="ks-virtual-list"]')) continue;
        if (el.scrollHeight > el.clientHeight + 4 && (el.tagName === 'BUTTON' || el.getAttribute('role') === 'button' || el.getAttribute('role') === 'tab' || cs.overflowY === 'hidden' || cs.overflowY === 'clip')) {
          clipped.push({
            tid: el.getAttribute('data-testid') || el.tagName,
            text: (el.textContent || '').slice(0, 32),
            sh: el.scrollHeight,
            ch: el.clientHeight,
            oy: cs.overflowY,
          });
        }
      }

      // Check pairwise sibling overlaps on direct children of flex containers in the active section.
      const flexContainers = sec.querySelectorAll('[data-testid]');
      for (const container of flexContainers) {
        const tid = container.getAttribute('data-testid') || '';
        if (tid === 'ks-virtual-list' || container.closest('[data-testid="ks-virtual-list"]')) continue;
        const cs = getComputedStyle(container);
        if (cs.display !== 'flex' && cs.display !== 'inline-flex') continue;
        const rects = [];
        for (const ch of container.children) {
          const ccs = getComputedStyle(ch);
          if (ccs.display === 'none' || ccs.visibility === 'hidden' || ccs.position === 'fixed' || ccs.position === 'absolute') continue;
          const cr = ch.getBoundingClientRect();
          if (cr.width <= 1 || cr.height <= 1) continue;
          rects.push({ tid: ch.getAttribute('data-testid') || ch.tagName, r: cr });
        }
        for (let i = 0; i < rects.length; i++) {
          for (let j = i + 1; j < rects.length; j++) {
            const a = rects[i].r;
            const b = rects[j].r;
            const eps = 1.5;
            if (a.left + a.width > b.left + eps && b.left + b.width > a.left + eps && a.top + a.height > b.top + eps && b.top + b.height > a.top + eps) {
              overlaps.push({ container: tid, a: rects[i].tid, b: rects[j].tid });
            }
          }
        }
      }

      // Check ScaledRow stacking geometry when Overview is mounted.
      let scaledRow = null;
      const row = document.querySelector('[data-testid="ks-scaled-row-demo"]');
      const lbl = document.querySelector('[data-testid="ks-scaled-row-label"]');
      const val = document.querySelector('[data-testid="ks-scaled-row-value"]');
      if (row && lbl && val) {
        const lr = lbl.getBoundingClientRect();
        const vr = val.getBoundingClientRect();
        scaledRow = {
          flexDirection: getComputedStyle(row).flexDirection,
          fontSizePx: parseFloat(getComputedStyle(val).fontSize),
          lblRect: { left: lr.left, top: lr.top, right: lr.right, bottom: lr.bottom, width: lr.width, height: lr.height },
          valRect: { left: vr.left, top: vr.top, right: vr.right, bottom: vr.bottom, width: vr.width, height: vr.height },
        };
      }

      const offenders = [];
      for (const el of sec.querySelectorAll('*')) {
        const cs = getComputedStyle(el);
        if (cs.display === 'none' || cs.visibility === 'hidden') continue;
        // Skip descendants clipped inside an explicit horizontal scroller (e.g. DatePicker 3x grid).
        const sx = el.closest('.nv-sx');
        if (sx && sx !== el) continue;
        const r = el.getBoundingClientRect();
        if (r.width === 0 && r.height === 0) continue;
        if (r.right > iw + 2) {
          offenders.push({
            tag: el.tagName,
            tid: el.getAttribute('data-testid') || '',
            right: Math.round(r.right),
            width: Math.round(r.width),
            text: (el.textContent || '').trim().slice(0, 40),
          });
        }
      }

      const readout = document.querySelector('[data-testid="ks-text-scale-readout"]')?.textContent?.trim() || '';
      return {
        ok: true,
        docSw,
        iw,
        rootSw,
        rootCw,
        mainSw,
        mainCw,
        offenders: offenders.slice(0, 8),
        clipped,
        overlaps: overlaps.slice(0, 8),
        scaledRow,
        readout,
      };
    })()`
  );

  if (!health.ok) {
    throw new Error(`[DynamicType ${label}] layout audit failed: ${JSON.stringify(health)}`);
  }
  if (health.docSw > health.iw + 2) {
    throw new Error(`[DynamicType ${label}] document horizontal overflow: scrollWidth=${health.docSw} > innerWidth=${health.iw}; offenders=${JSON.stringify(health.offenders)}`);
  }
  if (health.rootSw > health.rootCw + 2) {
    throw new Error(`[DynamicType ${label}] kitchen-sink-root horizontal overflow: scrollWidth=${health.rootSw} > clientWidth=${health.rootCw}; offenders=${JSON.stringify(health.offenders)}`);
  }
  if (health.mainCw > 0 && health.mainSw > health.mainCw + 2) {
    throw new Error(`[DynamicType ${label}] ks-main-scroll horizontal overflow: scrollWidth=${health.mainSw} > clientWidth=${health.mainCw}; offenders=${JSON.stringify(health.offenders)}`);
  }
  if (health.clipped.length > 0) {
    throw new Error(`[DynamicType ${label}] clipped controls detected: ${JSON.stringify(health.clipped.slice(0, 6))}`);
  }
  if (health.overlaps.length > 0) {
    throw new Error(`[DynamicType ${label}] sibling overlaps detected: ${JSON.stringify(health.overlaps.slice(0, 6))}`);
  }
  return health;
}

async function auditOpenOverlay(evalJs, cdp, overlayTid, label) {
  const res = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="${overlayTid}"]');
      if (!el) return { ok: false, reason: 'missing overlay ${overlayTid}' };
      const r = el.getBoundingClientRect();
      const iw = window.innerWidth;
      const ih = window.innerHeight;
      const cs = getComputedStyle(el);
      const clipped = [];
      for (const ctrl of el.querySelectorAll('button, [role="button"], [role="menuitem"], [role="option"], [role="gridcell"]')) {
        const cr = ctrl.getBoundingClientRect();
        if (cr.width <= 1 || cr.height <= 1) continue;
        const ccs = getComputedStyle(ctrl);
        if (ccs.overflowY === 'auto' || ccs.overflowY === 'scroll') continue;
        if (ctrl.scrollHeight > ctrl.clientHeight + 4) {
          clipped.push({ tid: ctrl.getAttribute('data-testid') || ctrl.tagName, sh: ctrl.scrollHeight, ch: ctrl.clientHeight });
        }
      }
      return {
        ok: r.width > 0 && r.height > 0,
        left: Math.round(r.left),
        top: Math.round(r.top),
        right: Math.round(r.right),
        bottom: Math.round(r.bottom),
        width: Math.round(r.width),
        height: Math.round(r.height),
        iw,
        ih,
        overflowY: cs.overflowY,
        clipped: clipped.slice(0, 6),
      };
    })()`
  );
  if (!res.ok) {
    throw new Error(`[DynamicType Overlay ${label}] ${overlayTid} not visible: ${JSON.stringify(res)}`);
  }
  if (res.left < -2 || res.right > res.iw + 2) {
    throw new Error(`[DynamicType Overlay ${label}] ${overlayTid} overflowed horizontal viewport: ${JSON.stringify(res)}`);
  }
  if (res.bottom > res.ih + 2) {
    throw new Error(`[DynamicType Overlay ${label}] ${overlayTid} overflowed vertical viewport: ${JSON.stringify(res)}`);
  }
  if (res.clipped.length > 0) {
    throw new Error(`[DynamicType Overlay ${label}] ${overlayTid} clipped child controls: ${JSON.stringify(res.clipped)}`);
  }
  return res;
}

/**
 * Presses a real `Escape` (keyDown + keyUp carrying `windowsVirtualKeyCode` 27, without which
 * Chromium raises no native close request) and asserts the browser's close request closed
 * `overlayTid` ([INV:close-request-single-path]): popovers and dialogs close natively, not in-app.
 */
async function closeWithEscape(cdp, waitForCondition, overlayTid, label) {
  for (const type of ["keyDown", "keyUp"]) {
    await cdp.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  }
  await waitForCondition(
    cdp,
    `${label}: Escape closed ${overlayTid}`,
    new Function(`return !document.querySelector('[data-testid="${overlayTid}"]')?.matches(':popover-open, [open]');`)
  );
}

export async function runDynamicTypeBehavioralSuite({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  setViewport,
  capturePng,
  qaDir,
}) {
  const findByTestId = (tid) => `document.querySelector('#app [data-testid="${tid}"]')`;

  await setViewport(cdp, 1280, 840, false);
  await clickElement(cdp, findByTestId("ks-nav-overview"), "Navigate to Overview for Dynamic Type QA");
  await waitForCondition(
    cdp,
    "Overview mounted with Dynamic Type showcase",
    () => Boolean(document.querySelector('[data-testid="ks-dynamic-type-card"]'))
  );

  // 1. Desktop 100%: inline ScaledRow, baseline ~15px body font, zero overflow
  await evalJs(cdp, `document.querySelector('[data-testid="ks-dynamic-type-card"]')?.scrollIntoView({ block: 'center' })`);
  const d100 = await auditLayoutHealth(evalJs, cdp, "section-overview", "desktop-100");
  if (!d100.readout.includes("100%") || !d100.scaledRow) {
    throw new Error(`Expected 100% readout + scaledRow on desktop, got ${JSON.stringify(d100)}`);
  }
  const sz100 = d100.scaledRow.fontSizePx;
  if (!(sz100 >= 14.0 && sz100 <= 16.5)) {
    throw new Error(`Expected ~15px body font at 100%, got ${sz100}px`);
  }
  if (d100.scaledRow.flexDirection !== "row" || d100.scaledRow.valRect.left < d100.scaledRow.lblRect.right - 2) {
    throw new Error(`Expected inline horizontal ScaledRow at 100%, got ${JSON.stringify(d100.scaledRow)}`);
  }
  await evalJs(cdp, `(() => { const el = document.querySelector('[data-testid="ks-main-scroll"]'); if (el) el.scrollTop = 0; })()`);
  await capturePng(cdp, qaDir, "desktop-dt-100");

  const clickWorkbenchScale = async (scaleId, desc) => {
    await clickElement(cdp, findByTestId("ks-workbench-toggle"), `Open Workbench (${desc})`);
    await waitForCondition(cdp, `Workbench open (${desc})`, () => Boolean(document.querySelector('[data-testid="ks-workbench-panel"]')));
    await clickElement(cdp, findByTestId(scaleId), desc);
    await clickElement(cdp, findByTestId("ks-workbench-toggle"), `Close Workbench (${desc})`);
    await waitForCondition(cdp, `Workbench closed (${desc})`, () => !document.querySelector('[data-testid="ks-workbench-panel"]'));
  };

  // 2. Desktop 150%: ScaledRow switches to vertical column stacking, strictly larger font
  await clickWorkbenchScale("ks-text-scale-150", "Switch Dynamic Type to 150%");
  await waitForCondition(
    cdp,
    "Dynamic Type readout updated to 150%",
    () => (document.querySelector('[data-testid="ks-text-scale-readout"]')?.textContent || "").includes("150%")
  );
  await evalJs(cdp, `document.querySelector('[data-testid="ks-dynamic-type-card"]')?.scrollIntoView({ block: 'center' })`);
  const d150 = await auditLayoutHealth(evalJs, cdp, "section-overview", "desktop-150");
  const sz150 = d150.scaledRow.fontSizePx;
  if (!(sz150 > sz100 * 1.45 && sz150 < sz100 * 1.55)) {
    throw new Error(`Expected 150% body font (~${(sz100 * 1.5).toFixed(1)}px), got ${sz150}px`);
  }
  if (
    d150.scaledRow.flexDirection !== "column" ||
    d150.scaledRow.valRect.top < d150.scaledRow.lblRect.bottom - 1
  ) {
    throw new Error(`Expected stacked column ScaledRow at 150%, got ${JSON.stringify(d150.scaledRow)}`);
  }

  // 3. Desktop 200%: exact 2x body size, stacked ScaledRow, zero overflow
  await clickWorkbenchScale("ks-text-scale-200", "Switch Dynamic Type to 200%");
  await waitForCondition(
    cdp,
    "Dynamic Type readout updated to 200%",
    () => (document.querySelector('[data-testid="ks-text-scale-readout"]')?.textContent || "").includes("200%")
  );
  await evalJs(cdp, `document.querySelector('[data-testid="ks-dynamic-type-card"]')?.scrollIntoView({ block: 'center' })`);
  const d200 = await auditLayoutHealth(evalJs, cdp, "section-overview", "desktop-200");
  const sz200 = d200.scaledRow.fontSizePx;
  if (!(sz200 > sz150 * 1.25 && sz200 >= sz100 * 1.95 && sz200 <= sz100 * 2.05)) {
    throw new Error(`Expected 200% body font (~${(sz100 * 2).toFixed(1)}px), got ${sz200}px`);
  }
  if (
    d200.scaledRow.flexDirection !== "column" ||
    d200.scaledRow.valRect.top < d200.scaledRow.lblRect.bottom - 1
  ) {
    throw new Error(`Expected stacked column ScaledRow at 200%, got ${JSON.stringify(d200.scaledRow)}`);
  }
  await capturePng(cdp, qaDir, "desktop-dt-200");

  // 4. Desktop 300%: exact 3x body size (zero double-scaling), zero overflow on Overview & Forms
  await clickWorkbenchScale("ks-text-scale-300", "Switch Dynamic Type to 300%");
  await waitForCondition(
    cdp,
    "Dynamic Type readout updated to 300%",
    () => (document.querySelector('[data-testid="ks-text-scale-readout"]')?.textContent || "").includes("300%")
  );
  await evalJs(cdp, `document.querySelector('[data-testid="ks-dynamic-type-card"]')?.scrollIntoView({ block: 'center' })`);
  const d300 = await auditLayoutHealth(evalJs, cdp, "section-overview", "desktop-300-overview");
  const sz300 = d300.scaledRow.fontSizePx;
  if (!(sz300 >= sz100 * 2.95 && sz300 <= sz100 * 3.05)) {
    throw new Error(`Expected exact 300% body font (~${(sz100 * 3).toFixed(1)}px, zero double-scaling), got ${sz300}px`);
  }
  if (
    d300.scaledRow.flexDirection !== "column" ||
    d300.scaledRow.valRect.top < d300.scaledRow.lblRect.bottom - 1
  ) {
    throw new Error(`Expected stacked column ScaledRow at 300%, got ${JSON.stringify(d300.scaledRow)}`);
  }
  await capturePng(cdp, qaDir, "desktop-dt-300-cards");
  await evalJs(cdp, `(() => { const el = document.querySelector('[data-testid="kitchen-sink-root"]'); if (el) el.scrollTop = 0; })()`);
  await capturePng(cdp, qaDir, "desktop-dt-300-top");

  // Audit Desktop 100% Layout chat composer is single-line horizontal (not prematurely wrapped).
  await clickWorkbenchScale("ks-text-scale-100", "Switch to 100% for Layout composer check");
  await waitForCondition(
    cdp,
    "Dynamic Type reset to 100% for Layout check",
    () => (document.querySelector('[data-testid="ks-text-scale-readout"]')?.textContent || "").includes("100%")
  );
  await clickElement(cdp, findByTestId("ks-nav-layout"), "Navigate to Layout at Desktop 100%");
  await waitForCondition(cdp, "Layout mounted at 100%", () => Boolean(document.querySelector('[data-testid="section-layout"]')));
  await auditLayoutHealth(evalJs, cdp, "section-layout", "desktop-100-layout");
  const composer100 = await evalJs(
    cdp,
    `(() => {
      const inp = document.querySelector('[data-testid="ks-chat-composer"]')?.getBoundingClientRect();
      const btn = document.querySelector('[data-testid="ks-chat-send"]')?.getBoundingClientRect();
      if (!inp || !btn) return { ok: false };
      return { ok: true, inpTop: inp.top, inpBottom: inp.bottom, inpRight: inp.right, btnLeft: btn.left, btnTop: btn.top, btnBottom: btn.bottom };
    })()`
  );
  if (!composer100.ok || composer100.btnLeft < composer100.inpRight - 2 || Math.abs(composer100.btnBottom - composer100.inpBottom) > 8) {
    throw new Error(`Expected Layout ScaledRow chat composer to stay 1-line at 100% Desktop, got ${JSON.stringify(composer100)}`);
  }
  await evalJs(cdp, `document.querySelector('[data-testid="ks-chat-composer"]')?.scrollIntoView({ block: 'center' })`);
  await capturePng(cdp, qaDir, "desktop-dt-100-layout");

  // Verify nested span.nv inside `.nv-sx` horizontal scroller resolves `max-width: none`.
  const sxProbe = await evalJs(
    cdp,
    `(() => {
      const wrap = document.createElement('div');
      wrap.className = 'nv nv-sx';
      wrap.style.cssText = 'position:fixed;left:-9999px;top:0;width:120px;overflow-x:auto;';
      const inner = document.createElement('div');
      inner.className = 'nv';
      const span = document.createElement('span');
      span.className = 'nv';
      span.style.whiteSpace = 'pre';
      span.textContent = 'a_very_long_unbroken_preformatted_code_token_exceeding_120px';
      inner.appendChild(span);
      wrap.appendChild(inner);
      document.body.appendChild(wrap);
      const maxW = getComputedStyle(span).maxWidth;
      wrap.remove();
      return maxW;
    })()`
  );
  if (sxProbe !== 'none') {
    throw new Error(`Expected nested span.nv inside .nv-sx to have maxWidth='none', got '${sxProbe}'`);
  }

  // Switch back to Desktop 300% and audit ALL 5 sections + open overlays!
  await clickWorkbenchScale("ks-text-scale-300", "Switch to 300% for full 5-section Desktop audit");
  await waitForCondition(
    cdp,
    "Layout composer stacked vertically at 300%",
    () => {
      const inp = document.querySelector('[data-testid="ks-chat-composer"]')?.getBoundingClientRect();
      const btn = document.querySelector('[data-testid="ks-chat-send"]')?.getBoundingClientRect();
      return Boolean(inp && btn && btn.top >= inp.bottom - 2);
    }
  );
  await auditLayoutHealth(evalJs, cdp, "section-layout", "desktop-300-layout");

  await clickElement(cdp, findByTestId("ks-nav-forms"), "Navigate to Forms at Desktop 300%");
  await waitForCondition(cdp, "Forms mounted at 300%", () => Boolean(document.querySelector('[data-testid="section-forms"]')));
  await auditLayoutHealth(evalJs, cdp, "section-forms", "desktop-300-forms");

  await clickElement(cdp, findByTestId("ks-nav-selection"), "Navigate to Selection at Desktop 300%");
  await waitForCondition(cdp, "Selection mounted at 300%", () => Boolean(document.querySelector('[data-testid="section-selection"]')));
  await auditLayoutHealth(evalJs, cdp, "section-selection", "desktop-300-selection");
  await evalJs(cdp, `document.querySelector('[data-testid="ks-combobox-multi-input"]')?.scrollIntoView({ block: 'center' })`);
  await clickElement(cdp, findByTestId("ks-combobox-multi-input"), "Open Multi Combobox at Desktop 300%");
  await waitForCondition(cdp, "Multi Combobox listbox open", () => Boolean(document.querySelector('[data-testid="ks-combobox-multi-listbox"]')));
  await auditOpenOverlay(evalJs, cdp, "ks-combobox-multi-listbox", "desktop-300-combobox");
  await closeWithEscape(cdp, waitForCondition, "ks-combobox-multi-listbox", "desktop-300");
  await evalJs(cdp, `document.querySelector('[data-testid="ks-date-picker-trigger"]')?.scrollIntoView({ block: 'center' })`);
  await clickElement(cdp, findByTestId("ks-date-picker-trigger"), "Open DatePicker at Desktop 300%");
  await waitForCondition(cdp, "DatePicker dialog open", () => Boolean(document.querySelector('[data-testid="ks-date-picker-dialog"]')));
  await auditOpenOverlay(evalJs, cdp, "ks-date-picker-dialog", "desktop-300-datepicker");
  await closeWithEscape(cdp, waitForCondition, "ks-date-picker-dialog", "desktop-300");
  await evalJs(cdp, `document.querySelector('[data-testid="ks-date-range-picker-trigger"]')?.scrollIntoView({ block: 'center' })`);
  await clickElement(cdp, findByTestId("ks-date-range-picker-trigger"), "Open DateRangePicker at Desktop 300%");
  await waitForCondition(cdp, "DateRangePicker dialog open", () => Boolean(document.querySelector('[data-testid="ks-date-range-picker-dialog"]')));
  await auditOpenOverlay(evalJs, cdp, "ks-date-range-picker-dialog", "desktop-300-daterange");
  await closeWithEscape(cdp, waitForCondition, "ks-date-range-picker-dialog", "desktop-300");

  await clickElement(cdp, findByTestId("ks-nav-overlays"), "Navigate to Overlays at Desktop 300%");
  await waitForCondition(cdp, "Overlays mounted at 300%", () => Boolean(document.querySelector('[data-testid="section-overlays"]')));
  await auditLayoutHealth(evalJs, cdp, "section-overlays", "desktop-300-overlays");
  await clickElement(cdp, findByTestId("ks-open-dialog"), "Open Dialog at Desktop 300%");
  await waitForCondition(cdp, "Dialog open at Desktop 300%", () => Boolean(document.querySelector('[data-testid="ks-dialog"][open]')));
  await auditOpenOverlay(evalJs, cdp, "ks-dialog", "desktop-300-dialog");
  await clickElement(cdp, findByTestId("ks-dialog-close"), "Close Dialog at Desktop 300%");
  await clickElement(cdp, findByTestId("ks-open-modal"), "Open Modal at Desktop 300%");
  await waitForCondition(cdp, "Modal open at Desktop 300%", () => Boolean(document.querySelector('[data-testid="ks-modal"][open]')));
  await auditOpenOverlay(evalJs, cdp, "ks-modal", "desktop-300-modal");
  await clickElement(cdp, findByTestId("ks-modal-close"), "Close Modal at Desktop 300%");
  await evalJs(cdp, `document.querySelector('[data-testid="ks-sheet-half"]')?.scrollIntoView({ block: 'center' })`);
  await clickElement(cdp, findByTestId("ks-sheet-half"), "Open BottomSheet at Desktop 300%");
  await waitForCondition(cdp, "BottomSheet open at Desktop 300%", () => Boolean(document.querySelector('[data-testid="ks-bottom-sheet"]')));
  await auditOpenOverlay(evalJs, cdp, "ks-bottom-sheet", "desktop-300-bottomsheet");
  await clickElement(cdp, findByTestId("ks-sheet-close"), "Close BottomSheet at Desktop 300%");
  await evalJs(cdp, `document.querySelector('[data-testid="ks-popover-trigger"]')?.scrollIntoView({ block: 'center' })`);
  await clickElement(cdp, findByTestId("ks-popover-trigger"), "Open Popover at Desktop 300%");
  await waitForCondition(cdp, "Popover open at Desktop 300%", () => Boolean(document.querySelector('[data-testid="ks-popover-content"]')));
  await auditOpenOverlay(evalJs, cdp, "ks-popover-content", "desktop-300-popover");
  await clickElement(cdp, findByTestId("ks-popover-trigger"), "Close Popover at Desktop 300%");
  await clickElement(cdp, findByTestId("ks-dropdown-trigger"), "Open DropdownMenu at Desktop 300%");
  await waitForCondition(cdp, "DropdownMenu open at Desktop 300%", () => Boolean(document.querySelector('[data-testid="ks-dropdown-menu"]')));
  await auditOpenOverlay(evalJs, cdp, "ks-dropdown-menu", "desktop-300-dropdown");
  await clickElement(cdp, findByTestId("ks-dropdown-trigger"), "Close DropdownMenu at Desktop 300%");
  await evalJs(cdp, `document.querySelector('[data-testid="ks-tooltip-trigger"]')?.focus()`);
  await waitForCondition(cdp, "Tooltip open at Desktop 300%", () => Boolean(document.querySelector('[data-testid="ks-tooltip-bubble"]')));
  await auditOpenOverlay(evalJs, cdp, "ks-tooltip-bubble", "desktop-300-tooltip");
  await evalJs(cdp, `document.querySelector('[data-testid="ks-tooltip-trigger"]')?.blur()`);

  await clickElement(cdp, findByTestId("ks-nav-overview"), "Return to Overview");
  await waitForCondition(cdp, "Overview remounted", () => Boolean(document.querySelector('[data-testid="section-overview"]')));

  // 5. Mobile (390x844) at 100%, 200%, 300% (Overview + Forms)
  await clickWorkbenchScale("ks-text-scale-100", "Reset Dynamic Type to 100% before Mobile QA");
  await waitForCondition(
    cdp,
    "Dynamic Type reset to 100%",
    () => (document.querySelector('[data-testid="ks-text-scale-readout"]')?.textContent || "").includes("100%")
  );
  await setViewport(cdp, 390, 844, true);
  await evalJs(cdp, `document.querySelector('[data-testid="ks-dynamic-type-card"]')?.scrollIntoView({ block: 'center' })`);
  await auditLayoutHealth(evalJs, cdp, "section-overview", "mobile-100");
  await capturePng(cdp, qaDir, "mobile-dt-100");

  await clickWorkbenchScale("ks-text-scale-200", "Mobile Dynamic Type 200%");
  await waitForCondition(
    cdp,
    "Mobile Dynamic Type 200%",
    () => (document.querySelector('[data-testid="ks-text-scale-readout"]')?.textContent || "").includes("200%")
  );
  await evalJs(cdp, `document.querySelector('[data-testid="ks-dynamic-type-card"]')?.scrollIntoView({ block: 'center' })`);
  const m200 = await auditLayoutHealth(evalJs, cdp, "section-overview", "mobile-200");
  if (m200.scaledRow.flexDirection !== "column" || m200.scaledRow.valRect.top < m200.scaledRow.lblRect.bottom - 1) {
    throw new Error(`Expected stacked ScaledRow on Mobile 200%, got ${JSON.stringify(m200.scaledRow)}`);
  }
  await capturePng(cdp, qaDir, "mobile-dt-200-cards");

  await clickWorkbenchScale("ks-text-scale-300", "Mobile Dynamic Type 300%");
  await waitForCondition(
    cdp,
    "Mobile Dynamic Type 300%",
    () => (document.querySelector('[data-testid="ks-text-scale-readout"]')?.textContent || "").includes("300%")
  );
  await evalJs(cdp, `document.querySelector('[data-testid="ks-dynamic-type-card"]')?.scrollIntoView({ block: 'center' })`);
  const m300 = await auditLayoutHealth(evalJs, cdp, "section-overview", "mobile-300-overview");
  if (m300.scaledRow.flexDirection !== "column" || m300.scaledRow.valRect.top < m300.scaledRow.lblRect.bottom - 1) {
    throw new Error(`Expected stacked ScaledRow on Mobile 300%, got ${JSON.stringify(m300.scaledRow)}`);
  }
  await capturePng(cdp, qaDir, "mobile-dt-300-cards");

  await clickElement(cdp, findByTestId("ks-mobile-tab-forms"), "Mobile Forms at 300%");
  await waitForCondition(cdp, "Mobile Forms mounted at 300%", () => Boolean(document.querySelector('[data-testid="section-forms"]')));
  await evalJs(cdp, `document.querySelector('[data-testid="ks-mobile-autofill-selection-card"]')?.scrollIntoView({ block: 'center' })`);
  await auditLayoutHealth(evalJs, cdp, "section-forms", "mobile-300-forms");
  await capturePng(cdp, qaDir, "mobile-dt-300-forms");

  // Mobile 390x844 @ 300%: Selection (DatePicker + Combobox) & Overlays (Dialog, BottomSheet, Popover, Dropdown, Toast) & Layout
  await clickElement(cdp, findByTestId("ks-mobile-tab-selection"), "Mobile Selection at 300%");
  await waitForCondition(cdp, "Mobile Selection mounted at 300%", () => Boolean(document.querySelector('[data-testid="section-selection"]')));
  await auditLayoutHealth(evalJs, cdp, "section-selection", "mobile-300-selection");
  await evalJs(cdp, `document.querySelector('[data-testid="ks-date-picker-trigger"]')?.scrollIntoView({ block: 'center' })`);
  await clickElement(cdp, findByTestId("ks-date-picker-trigger"), "Open DatePicker on Mobile 300%");
  await waitForCondition(cdp, "DatePicker dialog open on Mobile 300%", () => Boolean(document.querySelector('[data-testid="ks-date-picker-dialog"]')));
  await auditOpenOverlay(evalJs, cdp, "ks-date-picker-dialog", "mobile-300-datepicker");
  await capturePng(cdp, qaDir, "mobile-dt-300-datepicker");
  await closeWithEscape(cdp, waitForCondition, "ks-date-picker-dialog", "mobile-300");

  await clickElement(cdp, findByTestId("ks-mobile-tab-overlays"), "Mobile Overlays at 300%");
  await waitForCondition(cdp, "Mobile Overlays mounted at 300%", () => Boolean(document.querySelector('[data-testid="section-overlays"]')));
  await auditLayoutHealth(evalJs, cdp, "section-overlays", "mobile-300-overlays");
  await clickElement(cdp, findByTestId("ks-toast-info"), "Push Toast on Mobile 300%");
  await waitForCondition(cdp, "Toast viewport visible on Mobile 300%", () => Boolean(document.querySelector('[data-testid="nv-toast-viewport"]')));
  await auditOpenOverlay(evalJs, cdp, "nv-toast-viewport", "mobile-300-toast");
  await clickElement(cdp, findByTestId("ks-open-dialog"), "Open Dialog on Mobile 300%");
  await waitForCondition(cdp, "Dialog open on Mobile 300%", () => Boolean(document.querySelector('[data-testid="ks-dialog"][open]')));
  await auditOpenOverlay(evalJs, cdp, "ks-dialog", "mobile-300-dialog");
  await capturePng(cdp, qaDir, "mobile-dt-300-dialog");
  await clickElement(cdp, findByTestId("ks-dialog-close"), "Close Dialog on Mobile 300%");
  await clickElement(cdp, findByTestId("ks-toast-clear"), "Clear Toasts on Mobile 300%");
  await evalJs(cdp, `document.querySelector('[data-testid="ks-sheet-half"]')?.scrollIntoView({ block: 'center' })`);
  await clickElement(cdp, findByTestId("ks-sheet-half"), "Open BottomSheet on Mobile 300%");
  await waitForCondition(cdp, "BottomSheet open on Mobile 300%", () => Boolean(document.querySelector('[data-testid="ks-bottom-sheet"]')));
  await auditOpenOverlay(evalJs, cdp, "ks-bottom-sheet", "mobile-300-bottomsheet");
  await capturePng(cdp, qaDir, "mobile-dt-300-bottomsheet");
  await clickElement(cdp, findByTestId("ks-sheet-close"), "Close BottomSheet on Mobile 300%");
  await evalJs(cdp, `document.querySelector('[data-testid="ks-popover-trigger"]')?.scrollIntoView({ block: 'center' })`);
  await clickElement(cdp, findByTestId("ks-popover-trigger"), "Open Popover on Mobile 300%");
  await waitForCondition(cdp, "Popover open on Mobile 300%", () => Boolean(document.querySelector('[data-testid="ks-popover-content"]')));
  await auditOpenOverlay(evalJs, cdp, "ks-popover-content", "mobile-300-popover");
  await clickElement(cdp, findByTestId("ks-popover-trigger"), "Close Popover on Mobile 300%");
  await clickElement(cdp, findByTestId("ks-dropdown-trigger"), "Open DropdownMenu on Mobile 300%");
  await waitForCondition(cdp, "DropdownMenu open on Mobile 300%", () => Boolean(document.querySelector('[data-testid="ks-dropdown-menu"]')));
  await auditOpenOverlay(evalJs, cdp, "ks-dropdown-menu", "mobile-300-dropdown");
  await clickElement(cdp, findByTestId("ks-dropdown-trigger"), "Close DropdownMenu on Mobile 300%");

  await clickElement(cdp, findByTestId("ks-mobile-tab-layout"), "Mobile Layout at 300%");
  await waitForCondition(cdp, "Mobile Layout mounted at 300%", () => Boolean(document.querySelector('[data-testid="section-layout"]')));
  await auditLayoutHealth(evalJs, cdp, "section-layout", "mobile-300-layout");

  // 5b. WCAG 1.4.10 320x640 @ 300%: ToastViewport + Dialog + BottomSheet + DatePicker must fit strictly inside 320px
  await setViewport(cdp, 320, 640, true);
  await clickElement(cdp, findByTestId("ks-mobile-tab-overlays"), "WCAG 320px Overlays at 300%");
  await waitForCondition(cdp, "WCAG 320px Overlays mounted", () => Boolean(document.querySelector('[data-testid="section-overlays"]')));
  await auditLayoutHealth(evalJs, cdp, "section-overlays", "wcag320-300-overlays");
  await clickElement(cdp, findByTestId("ks-toast-info"), "Push Toast at WCAG 320px 300%");
  await waitForCondition(cdp, "Toast viewport visible at 320px", () => Boolean(document.querySelector('[data-testid="nv-toast-viewport"]')));
  await auditOpenOverlay(evalJs, cdp, "nv-toast-viewport", "wcag320-300-toast");
  await capturePng(cdp, qaDir, "wcag320-dt-300-toast");
  await clickElement(cdp, `document.querySelector('[data-testid="nv-toast-viewport"] button')`, "Dismiss Toast directly at WCAG 320px 300%");
  await waitForCondition(cdp, "Toast dismissed at 320px", () => !document.querySelector('[data-testid="nv-toast-viewport"]'));
  await evalJs(cdp, `document.querySelector('[data-testid="ks-open-dialog"]')?.scrollIntoView({ block: 'center' })`);
  await clickElement(cdp, findByTestId("ks-open-dialog"), "Open Dialog at WCAG 320px 300%");
  await waitForCondition(cdp, "Dialog open at 320px", () => Boolean(document.querySelector('[data-testid="ks-dialog"][open]')));
  await auditOpenOverlay(evalJs, cdp, "ks-dialog", "wcag320-300-dialog");
  await capturePng(cdp, qaDir, "wcag320-dt-300-dialog");
  await clickElement(cdp, findByTestId("ks-dialog-close"), "Close Dialog at 320px");
  await evalJs(cdp, `document.querySelector('[data-testid="ks-sheet-half"]')?.scrollIntoView({ block: 'center' })`);
  await clickElement(cdp, findByTestId("ks-sheet-half"), "Open BottomSheet at WCAG 320px 300%");
  await waitForCondition(cdp, "BottomSheet open at 320px", () => Boolean(document.querySelector('[data-testid="ks-bottom-sheet"]')));
  await auditOpenOverlay(evalJs, cdp, "ks-bottom-sheet", "wcag320-300-bottomsheet");
  await clickElement(cdp, findByTestId("ks-sheet-close"), "Close BottomSheet at 320px");

  await clickElement(cdp, findByTestId("ks-mobile-tab-selection"), "WCAG 320px Selection at 300%");
  await waitForCondition(cdp, "WCAG 320px Selection mounted", () => Boolean(document.querySelector('[data-testid="section-selection"]')));
  await evalJs(cdp, `document.querySelector('[data-testid="ks-date-picker-trigger"]')?.scrollIntoView({ block: 'center' })`);
  await clickElement(cdp, findByTestId("ks-date-picker-trigger"), "Open DatePicker at WCAG 320px 300%");
  await waitForCondition(cdp, "DatePicker dialog open at 320px", () => Boolean(document.querySelector('[data-testid="ks-date-picker-dialog"]')));
  await auditOpenOverlay(evalJs, cdp, "ks-date-picker-dialog", "wcag320-300-datepicker");
  await capturePng(cdp, qaDir, "wcag320-dt-300-datepicker");
  await closeWithEscape(cdp, waitForCondition, "ks-date-picker-dialog", "wcag320-300");

  await setViewport(cdp, 390, 844, true);

  // Return to Overview + 100% (clears TraitScope override -> tracks live browser font size) + Desktop
  await clickElement(cdp, findByTestId("ks-mobile-tab-overview"), "Return to Overview from Mobile Forms");
  await waitForCondition(cdp, "Overview mounted", () => Boolean(document.querySelector('[data-testid="section-overview"]')));
  await clickWorkbenchScale("ks-text-scale-100", "Clear interactive Dynamic Type override");
  await waitForCondition(
    cdp,
    "Dynamic Type returned to 100%",
    () => (document.querySelector('[data-testid="ks-text-scale-readout"]')?.textContent || "").includes("100%")
  );
  await setViewport(cdp, 1280, 840, false);

  // 6. Live browser Dynamic Type via CDP Page.setFontSizes({ standard: 32 }) + html { font-size: 62.5% } immunity
  try {
    await evalJs(
      cdp,
      `(() => {
        let s = document.getElementById('nv-dt-625');
        if (!s) {
          s = document.createElement('style');
          s.id = 'nv-dt-625';
          s.textContent = 'html { font-size: 62.5% !important; }';
          document.head.appendChild(s);
        }
      })()`
    );
    await cdp.send("Page.setFontSizes", { fontSizes: { standard: 32 } });
    await waitForCondition(
      cdp,
      "system-env host ResizeObserver probe detected browser 32px standard font (200%) despite html { font-size: 62.5% }",
      () => (document.querySelector('[data-testid="ks-text-scale-readout"]')?.textContent || "").includes("200%"),
      8000
    );
    await evalJs(cdp, `document.querySelector('[data-testid="ks-dynamic-type-card"]')?.scrollIntoView({ block: 'center' })`);
    const live200 = await auditLayoutHealth(evalJs, cdp, "section-overview", "live-cdp-32px-625-immunity");
    const liveSz = live200.scaledRow.fontSizePx;
    if (!(liveSz >= sz100 * 1.95 && liveSz <= sz100 * 2.05)) {
      throw new Error(
        `Expected exact 200% (~${(sz100 * 2).toFixed(1)}px) under Page.setFontSizes(32) + html 62.5%, got ${liveSz}px`
      );
    }
    if (
      live200.scaledRow.flexDirection !== "column" ||
      live200.scaledRow.valRect.top < live200.scaledRow.lblRect.bottom - 1
    ) {
      throw new Error(`Expected live browser 200% to stack ScaledRow, got ${JSON.stringify(live200.scaledRow)}`);
    }
  } finally {
    await cdp.send("Page.setFontSizes", { fontSizes: { standard: 16 } });
    await evalJs(cdp, `document.getElementById('nv-dt-625')?.remove();`);
    await waitForCondition(
      cdp,
      "system-env host restored 100% after Page.setFontSizes(16)",
      () => (document.querySelector('[data-testid="ks-text-scale-readout"]')?.textContent || "").includes("100%"),
      8000
    );
    await evalJs(cdp, `(() => { const el = document.querySelector('[data-testid="ks-main-scroll"]'); if (el) el.scrollTop = 0; })()`);
  }
}
