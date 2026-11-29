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
      // for zero vertical clipping and non-zero geometry.
      const clipped = [];
      const controls = sec.querySelectorAll('button, [role="button"], [role="tab"], input, textarea, [data-testid^="ks-"]');
      for (const el of controls) {
        const r = el.getBoundingClientRect();
        if (r.width === 0 && r.height === 0) continue;
        const cs = getComputedStyle(el);
        if (cs.display === 'none' || cs.visibility === 'hidden') continue;
        // Skip explicitly scrollable containers (textarea, virtual list, overflow:auto wrappers)
        if (el.tagName === 'TEXTAREA' || cs.overflowY === 'auto' || cs.overflowY === 'scroll') continue;
        if (el.scrollHeight > el.clientHeight + 3 && cs.overflowY === 'hidden') {
          clipped.push({
            tid: el.getAttribute('data-testid') || el.tagName,
            text: (el.textContent || '').slice(0, 32),
            sh: el.scrollHeight,
            ch: el.clientHeight,
          });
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
        const r = el.getBoundingClientRect();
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
  return health;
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

  // 2. Desktop 150%: ScaledRow switches to vertical column stacking, strictly larger font
  await clickElement(cdp, findByTestId("ks-text-scale-150"), "Switch Dynamic Type to 150%");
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
  await clickElement(cdp, findByTestId("ks-text-scale-200"), "Switch Dynamic Type to 200%");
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
  await clickElement(cdp, findByTestId("ks-text-scale-300"), "Switch Dynamic Type to 300%");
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

  // Audit Forms at Desktop 300% as well (Input, Checkbox, Switch, selectable token)
  await clickElement(cdp, findByTestId("ks-nav-forms"), "Navigate to Forms at Desktop 300%");
  await waitForCondition(cdp, "Forms mounted at 300%", () => Boolean(document.querySelector('[data-testid="section-forms"]')));
  await auditLayoutHealth(evalJs, cdp, "section-forms", "desktop-300-forms");
  await clickElement(cdp, findByTestId("ks-nav-overview"), "Return to Overview");
  await waitForCondition(cdp, "Overview remounted", () => Boolean(document.querySelector('[data-testid="section-overview"]')));

  // 5. Mobile (390x844) at 100%, 200%, 300% (Overview + Forms)
  await clickElement(cdp, findByTestId("ks-text-scale-100"), "Reset Dynamic Type to 100% before Mobile QA");
  await waitForCondition(
    cdp,
    "Dynamic Type reset to 100%",
    () => (document.querySelector('[data-testid="ks-text-scale-readout"]')?.textContent || "").includes("100%")
  );
  await setViewport(cdp, 390, 844, true);
  await evalJs(cdp, `document.querySelector('[data-testid="ks-dynamic-type-card"]')?.scrollIntoView({ block: 'center' })`);
  await auditLayoutHealth(evalJs, cdp, "section-overview", "mobile-100");
  await capturePng(cdp, qaDir, "mobile-dt-100");

  await clickElement(cdp, findByTestId("ks-text-scale-200"), "Mobile Dynamic Type 200%");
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

  await clickElement(cdp, findByTestId("ks-text-scale-300"), "Mobile Dynamic Type 300%");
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

  // Return to Overview + 100% (clears TraitScope override -> tracks live browser font size) + Desktop
  await clickElement(cdp, findByTestId("ks-mobile-tab-overview"), "Return to Overview from Mobile Forms");
  await waitForCondition(cdp, "Overview mounted", () => Boolean(document.querySelector('[data-testid="section-overview"]')));
  await clickElement(cdp, findByTestId("ks-text-scale-100"), "Clear interactive Dynamic Type override");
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
        let s = document.getElementById('nve-dt-625');
        if (!s) {
          s = document.createElement('style');
          s.id = 'nve-dt-625';
          s.textContent = 'html { font-size: 62.5% !important; }';
          document.head.appendChild(s);
        }
      })()`
    );
    await cdp.send("Page.setFontSizes", { fontSizes: { standard: 32 } });
    await waitForCondition(
      cdp,
      "WebThemeWatcher ResizeObserver probe detected browser 32px standard font (200%) despite html { font-size: 62.5% }",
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
    await evalJs(cdp, `document.getElementById('nve-dt-625')?.remove();`);
    await waitForCondition(
      cdp,
      "WebThemeWatcher restored 100% after Page.setFontSizes(16)",
      () => (document.querySelector('[data-testid="ks-text-scale-readout"]')?.textContent || "").includes("100%"),
      8000
    );
    await evalJs(cdp, `(() => { const el = document.querySelector('[data-testid="ks-main-scroll"]'); if (el) el.scrollTop = 0; })()`);
  }
}
