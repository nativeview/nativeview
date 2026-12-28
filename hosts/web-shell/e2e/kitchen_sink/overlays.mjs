import { runContextMenuScrubSuite } from "./context_menu_scrub.mjs";
import { capturePng, findByTestId, getRawRect, getRect } from "./helpers.mjs";
import { runIslandToastsShowcase } from "./island_toasts.mjs";

/**
 * Section 4: Overlays — Popover, DropdownMenu, hover Tooltip, Modal Dialog, BottomSheet drag,
 * clipped top-layer portal escape, MANUAL Toast, and Desktop Menu fallback.
 */
export async function runOverlaysSection({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  pressKey,
  qaDir,
}) {
  await clickElement(cdp, findByTestId("ks-nav-overlays"), "Navigate to Overlays section");
  await waitForCondition(cdp, "Overlays section mounted", () => Boolean(document.querySelector('[data-testid="section-overlays"]')));
  await capturePng(cdp, qaDir, "desktop-04-overlays");

  // Scroll the Popover/Dropdown row into center BEFORE snapshotting `ddBefore` so
  // `clickElement("ks-popover-trigger")`'s `scrollIntoView` is a 0px no-op and any real
  // layout shift from opening the Popover still fails the `<= 2px` check.
  await getRect(evalJs, cdp, "ks-popover-trigger");
  const ddBefore = await getRawRect(evalJs, cdp, "ks-dropdown-trigger");
  await clickElement(cdp, findByTestId("ks-popover-trigger"), "Open Popover");
  await waitForCondition(
    cdp,
    "Popover open in top layer",
    () => Boolean(document.querySelector('[data-testid="ks-popover-content"]')?.matches(":popover-open"))
  );
  await capturePng(cdp, qaDir, "desktop-04b-popover-open");
  const popCheck = await evalJs(
    cdp,
    `(() => {
      const trig = document.querySelector('[data-testid="ks-popover-trigger"]');
      const pop = document.querySelector('[data-testid="ks-popover-content"]');
      const dd = document.querySelector('[data-testid="ks-dropdown-trigger"]');
      const tr = trig.getBoundingClientRect();
      const pr = pop.getBoundingClientRect();
      const dr = dd.getBoundingClientRect();
      return {
        popoverOpen: pop.matches(':popover-open'),
        expanded: trig.getAttribute('aria-expanded'),
        inViewport: pr.left >= -1 && pr.top >= -1 && pr.right <= window.innerWidth + 1 && pr.bottom <= window.innerHeight + 1,
        adjacent: Math.abs(pr.top - tr.bottom) < 60 || Math.abs(tr.top - pr.bottom) < 60,
        ddLeft: dr.left,
        ddTop: dr.top,
      };
    })()`
  );
  if (
    !popCheck.popoverOpen ||
    popCheck.expanded !== "true" ||
    !popCheck.inViewport ||
    !popCheck.adjacent ||
    Math.abs(popCheck.ddTop - ddBefore.top) > 2
  ) {
    throw new Error(`Popover top-layer/layout-shift check failed: ${JSON.stringify({ popCheck, ddBefore })}`);
  }
  // Outside click light-dismisses Popover and syncs aria-expanded="false"; next click reopens on 1st click!
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: 10, y: 10, button: "left", clickCount: 1 });
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: 10, y: 10, button: "left", clickCount: 1 });
  await waitForCondition(
    cdp,
    "Popover light-dismissed on outside click",
    () => document.querySelector('[data-testid="ks-popover-trigger"]')?.getAttribute("aria-expanded") === "false"
  );
  await clickElement(cdp, findByTestId("ks-popover-trigger"), "Reopen Popover on 1st click");
  await waitForCondition(
    cdp,
    "Popover reopened on 1st click (no double-toggle)",
    () => Boolean(document.querySelector('[data-testid="ks-popover-content"]')?.matches(":popover-open"))
  );
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(
    cdp,
    "Popover dismissed on Escape",
    () => document.querySelector('[data-testid="ks-popover-trigger"]')?.getAttribute("aria-expanded") === "false"
  );

  // DropdownMenu: opens in top layer, selects item & closes cleanly.
  await clickElement(cdp, findByTestId("ks-dropdown-trigger"), "Open DropdownMenu");
  await waitForCondition(
    cdp,
    "DropdownMenu open in top layer",
    () => Boolean(document.querySelector('[data-testid="ks-dropdown-menu"]')?.matches(":popover-open"))
  );
  await capturePng(cdp, qaDir, "desktop-04c-dropdown-open");
  await clickElement(cdp, findByTestId("ks-dropdown-item-inspect"), "Select DropdownMenu item");
  await waitForCondition(
    cdp,
    "DropdownMenu closed after selection",
    () => document.querySelector('[data-testid="ks-dropdown-trigger"]')?.getAttribute("aria-expanded") === "false"
  );
  // Verify Toast appeared in ToastViewport and Dismiss button clears it cleanly.
  await waitForCondition(
    cdp,
    "Dropdown selection toast rendered",
    () => Boolean(document.querySelector('[data-testid="nv-toast-viewport"] [aria-label="Dismiss notification"]'))
  );
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="nv-toast-viewport"] [aria-label="Dismiss notification"]')`,
    "Dismiss dropdown selection toast"
  );
  await waitForCondition(
    cdp,
    "Toast dismissed cleanly",
    () => !document.querySelector('[data-testid="nv-toast-viewport"]')
  );

  // Hover Tooltip: pointerenter opens in top-layer :popover-open near anchor, pointerleave closes!
  const tipTrig = await getRect(evalJs, cdp, "ks-tooltip-trigger");
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: tipTrig.cx, y: tipTrig.cy, button: "none" });
  await waitForCondition(
    cdp,
    "Tooltip appeared in :popover-open top layer on pointer hover",
    () => Boolean(document.querySelector('[data-testid="ks-tooltip-bubble"]')?.matches(":popover-open"))
  );
  const tipCheck = await evalJs(
    cdp,
    `(() => {
      const t = document.querySelector('[data-testid="ks-tooltip-trigger"]').getBoundingClientRect();
      const b = document.querySelector('[data-testid="ks-tooltip-bubble"]').getBoundingClientRect();
      return {
        nearAnchor: Math.abs(t.top - b.bottom) < 60 || Math.abs(b.top - t.bottom) < 60,
        inViewport: b.left >= -1 && b.top >= -1 && b.right <= window.innerWidth + 1 && b.bottom <= window.innerHeight + 1,
      };
    })()`
  );
  if (!tipCheck.nearAnchor || !tipCheck.inViewport) {
    throw new Error(`Tooltip anchor proximity check failed: ${JSON.stringify(tipCheck)}`);
  }
  await capturePng(cdp, qaDir, "desktop-04d-tooltip-hover");
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 10, y: 10, button: "none" });
  await waitForCondition(
    cdp,
    "Tooltip dismissed on pointer leave",
    () => !document.querySelector('[data-testid="ks-tooltip-bubble"]')
  );

  // TooltipGroup toolbar: cold hover delays + animates, moving to neighbor switches instantly
  // (`data-instant="true"`) and dismisses the previous tooltip immediately.
  const toolSelect = await getRect(evalJs, cdp, "ks-tool-select-trigger");
  const toolFrame = await getRect(evalJs, cdp, "ks-tool-frame-trigger");
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: toolSelect.cx, y: toolSelect.cy, button: "none" });
  await waitForCondition(
    cdp,
    "Toolbar cold tooltip (Select) appeared after open delay",
    () => Boolean(document.querySelector('[data-testid="ks-tool-select-bubble"]')?.matches(":popover-open"))
  );
  const coldInstant = await evalJs(
    cdp,
    `document.querySelector('[data-testid="ks-tool-select-bubble"]')?.getAttribute('data-instant')`
  );
  if (coldInstant !== null) {
    throw new Error(`Cold toolbar tooltip must not set data-instant, got ${JSON.stringify(coldInstant)}`);
  }
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: toolFrame.cx, y: toolFrame.cy, button: "none" });
  await waitForCondition(
    cdp,
    "Toolbar neighbor tooltip (Frame) opened instantly and dismissed Select",
    () =>
      !document.querySelector('[data-testid="ks-tool-select-bubble"]') &&
      document.querySelector('[data-testid="ks-tool-frame-bubble"]')?.getAttribute("data-instant") === "true"
  );
  await capturePng(cdp, qaDir, "desktop-04d2-tooltip-group-handoff");
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 10, y: 10, button: "none" });
  await waitForCondition(
    cdp,
    "Toolbar tooltip dismissed on pointer leave",
    () => !document.querySelector('[data-testid="ks-tool-frame-bubble"]')
  );

  // Modal Dialog: :modal, centered in viewport, ARIA IDs valid, backdrop click & Esc both close cleanly!
  await clickElement(cdp, findByTestId("ks-open-dialog"), "Open Modal Dialog");
  await waitForCondition(
    cdp,
    "Modal Dialog open in :modal top layer",
    () => Boolean(document.querySelector('[data-testid="ks-dialog"]')?.matches(":modal"))
  );
  await capturePng(cdp, qaDir, "desktop-04e-dialog-open");
  const dlgCheck = await evalJs(
    cdp,
    `(() => {
      const d = document.querySelector('[data-testid="ks-dialog"]');
      const r = d.getBoundingClientRect();
      const lbl = d.getAttribute('aria-labelledby');
      const desc = d.getAttribute('aria-describedby');
      return {
        tag: d.tagName,
        modal: d.matches(':modal'),
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
        centeredX: Math.abs((r.left + r.right) / 2 - window.innerWidth / 2) < 20,
        centeredY: Math.abs((r.top + r.bottom) / 2 - window.innerHeight / 2) < 40,
        lblOk: Boolean(lbl && document.getElementById(lbl)),
        descOk: Boolean(desc && document.getElementById(desc)),
      };
    })()`
  );
  if (dlgCheck.tag !== "DIALOG" || !dlgCheck.modal || !dlgCheck.centeredX || !dlgCheck.centeredY || !dlgCheck.lblOk || !dlgCheck.descOk) {
    throw new Error(`Dialog modal/centering/ARIA check failed: ${JSON.stringify(dlgCheck)}`);
  }
  // Click modal backdrop outside dialog box -> closes via native `closedby="any"`!
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: 12, y: 12, button: "left", clickCount: 1 });
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: 12, y: 12, button: "left", clickCount: 1 });
  await waitForCondition(cdp, "Dialog closed on backdrop click", () => !document.querySelector('[data-testid="ks-dialog"]'));
  // Reopen and verify Escape closes cleanly too.
  await clickElement(cdp, findByTestId("ks-open-dialog"), "Reopen Modal Dialog for Escape check");
  await waitForCondition(
    cdp,
    "Modal Dialog reopened",
    () => Boolean(document.querySelector('[data-testid="ks-dialog"]')?.matches(":modal"))
  );
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(cdp, "Dialog closed on Escape", () => !document.querySelector('[data-testid="ks-dialog"]'));
  await waitForCondition(
    cdp,
    "Dialog Escape restored focus to ks-open-dialog",
    () => document.activeElement?.getAttribute("data-testid") === "ks-open-dialog"
  );
  // Button close must also restore focus to ks-open-dialog and ks-open-modal.
  await clickElement(cdp, findByTestId("ks-open-dialog"), "Reopen Dialog for button-close focus check");
  await waitForCondition(cdp, "Dialog open for button-close", () => Boolean(document.querySelector('[data-testid="ks-dialog"]')?.matches(":modal")));
  await clickElement(cdp, findByTestId("ks-dialog-close"), "Close Dialog via button");
  await waitForCondition(
    cdp,
    "Dialog button close restored focus to ks-open-dialog",
    () => !document.querySelector('[data-testid="ks-dialog"]') && document.activeElement?.getAttribute("data-testid") === "ks-open-dialog"
  );
  await clickElement(cdp, findByTestId("ks-open-modal"), "Open Modal for button-close focus check");
  await waitForCondition(cdp, "Modal open for button-close", () => Boolean(document.querySelector('[data-testid="ks-modal"]')?.matches(":modal")));
  await clickElement(cdp, findByTestId("ks-modal-close"), "Close Modal via button");
  await waitForCondition(
    cdp,
    "Modal button close restored focus to ks-open-modal",
    () => !document.querySelector('[data-testid="ks-modal"]') && document.activeElement?.getAttribute("data-testid") === "ks-open-modal"
  );

  // BottomSheet: opens in top layer docked at bottom, grab cursor, downward pointer drag dismisses/snaps!
  await clickElement(cdp, findByTestId("ks-sheet-half"), "Open BottomSheet Half");
  await waitForCondition(
    cdp,
    "BottomSheet open and settled at bottom in :modal top layer",
    () => {
      const s = document.querySelector('[data-testid="ks-bottom-sheet"]');
      if (!s || !s.matches(":modal")) return false;
      const sr = s.getBoundingClientRect();
      return Math.abs(sr.bottom - window.innerHeight) <= 8;
    }
  );
  await capturePng(cdp, qaDir, "desktop-04f-bottomsheet-open");
  const sheetInfo = await evalJs(
    cdp,
    `(() => {
      const s = document.querySelector('[data-testid="ks-bottom-sheet"]');
      const h = document.querySelector('[data-testid="ks-bottom-sheet-handle"]');
      const sr = s.getBoundingClientRect();
      const hr = h.getBoundingClientRect();
      return {
        bottomDelta: Math.abs(sr.bottom - window.innerHeight),
        handleCursor: getComputedStyle(h).cursor,
        hx: hr.left + hr.width / 2,
        hy: hr.top + hr.height / 2,
        fracBefore: Number(s.getAttribute('data-detent-fraction')),
      };
    })()`
  );
  if (sheetInfo.bottomDelta > 8 || sheetInfo.handleCursor !== "grab") {
    throw new Error(`BottomSheet docking/cursor check failed: ${JSON.stringify(sheetInfo)}`);
  }
  // Real pointer drag downward by 280px across 6 steps.
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: sheetInfo.hx, y: sheetInfo.hy, button: "none" });
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: sheetInfo.hx, y: sheetInfo.hy, button: "left", buttons: 1, clickCount: 1 });
  for (let i = 1; i <= 6; i++) {
    await cdp.send("Input.dispatchMouseEvent", {
      type: "mouseMoved",
      x: sheetInfo.hx,
      y: sheetInfo.hy + (i * 280) / 6,
      button: "left",
      buttons: 1,
    });
    await new Promise((r) => setTimeout(r, 20));
  }
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: sheetInfo.hx,
    y: sheetInfo.hy + 280,
    button: "left",
    buttons: 0,
    clickCount: 1,
  });
  await waitForCondition(
    cdp,
    "BottomSheet snapped lower or dismissed after downward pointer drag",
    () => {
      const s = document.querySelector('[data-testid="ks-bottom-sheet"]');
      if (!s) return true;
      return Number(s.getAttribute("data-detent-fraction")) < 0.45;
    }
  );
  // Dismiss if still snapped at Peek so following navigation is unobstructed.
  const stillSheet = await evalJs(cdp, `Boolean(document.querySelector('[data-testid="ks-bottom-sheet"]'))`);
  if (stillSheet) {
    await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await waitForCondition(cdp, "BottomSheet closed", () => !document.querySelector('[data-testid="ks-bottom-sheet"]'));
  }
  await waitForCondition(
    cdp,
    "BottomSheet dismiss restored focus to ks-sheet-half",
    () => document.activeElement?.getAttribute("data-testid") === "ks-sheet-half"
  );
  await waitForCondition(
    cdp,
    "SheetPresenter returned to idle after BottomSheet close",
    () => {
      const p = document.querySelector('[data-testid="ks-sheet-presenter"]');
      return Boolean(p && getComputedStyle(p).transform === "none" && getComputedStyle(p).filter === "none");
    }
  );

  // Edge-Anchored Sheets & Interactive Presenter: all 4 edges, stacked sheets, presenter scale/corners/dim/blur,
  // horizontal drag-to-dismiss, Liquid Glass sheet, and prefers-reduced-motion.
  const readPresenter = `(() => {
    const p = document.querySelector('[data-testid="ks-sheet-presenter"]');
    const cs = p ? getComputedStyle(p) : null;
    let scale = 1;
    if (cs && cs.transform && cs.transform !== 'none') {
      const m = cs.transform.match(/matrix\\(([^,]+)/);
      if (m) scale = parseFloat(m[1]);
    }
    return {
      transform: cs?.transform ?? 'missing',
      scale,
      radius: cs ? parseFloat(cs.borderTopLeftRadius) : 0,
      filter: cs?.filter ?? 'none',
    };
  })()`;

  // 1. Bottom edge + Card Scale presenter + stacked nested Trailing sheet + scrim tap dismiss.
  await clickElement(cdp, findByTestId("ks-edge-sheet-bottom"), "Open Edge Sheet (Bottom)");
  await waitForCondition(
    cdp,
    "Edge Sheet (Bottom) settled with presenter scale + corners",
    () => {
      const s = document.querySelector('[data-testid="ks-edge-sheet"]');
      const p = document.querySelector('[data-testid="ks-sheet-presenter"]');
      if (!s || !s.matches(":modal") || !p) return false;
      const sr = s.getBoundingClientRect();
      const cs = getComputedStyle(p);
      const m = cs.transform.match(/matrix\(([^,]+)/);
      const scale = m ? parseFloat(m[1]) : 1;
      return Math.abs(sr.bottom - window.innerHeight) <= 8 && scale < 0.96 && parseFloat(cs.borderTopLeftRadius) >= 12;
    }
  );
  const bottomPres = await evalJs(cdp, readPresenter);
  await capturePng(cdp, qaDir, "desktop-04i-edge-sheet-bottom-presenter");

  // Stack a nested Trailing sheet and verify compounded presenter scale.
  await clickElement(cdp, findByTestId("ks-edge-sheet-stack-btn"), "Open Stacked Nested Sheet");
  await waitForCondition(
    cdp,
    "Stacked Nested Sheet settled flush at right edge and presenter scale compounded",
    `() => {
      const n = document.querySelector('[data-testid="ks-edge-sheet-nested"]');
      const p = document.querySelector('[data-testid="ks-sheet-presenter"]');
      if (!n || !n.matches(":modal") || !p) return false;
      const nr = n.getBoundingClientRect();
      const m = getComputedStyle(p).transform.match(/matrix\\(([^,]+)/);
      const scale = m ? parseFloat(m[1]) : 1;
      return Math.abs(nr.right - window.innerWidth) <= 8 && scale < ${bottomPres.scale - 0.015};
    }`
  );
  await capturePng(cdp, qaDir, "desktop-04j-edge-sheet-stacked");
  await clickElement(cdp, findByTestId("ks-edge-sheet-nested-close"), "Close Stacked Nested Sheet");
  await waitForCondition(
    cdp,
    "Stacked Nested Sheet closed cleanly",
    () => !document.querySelector('[data-testid="ks-edge-sheet-nested"]')
  );
  // Scrim tap dismisses primary Bottom sheet and decays presenter back to idle.
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: 12, y: 12, button: "left", clickCount: 1 });
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: 12, y: 12, button: "left", clickCount: 1 });
  await waitForCondition(
    cdp,
    "Edge Sheet (Bottom) closed on scrim tap",
    () => !document.querySelector('[data-testid="ks-edge-sheet"]')
  );
  await waitForCondition(
    cdp,
    "Presenter decayed back to idle after scrim tap",
    () => {
      const p = document.querySelector('[data-testid="ks-sheet-presenter"]');
      return Boolean(p && getComputedStyle(p).transform === "none");
    }
  );

  // 2. Leading edge + Scale + Blur presenter + horizontal drag-to-dismiss.
  await clickElement(cdp, findByTestId("ks-presenter-blur"), "Select Scale + Blur presenter preset");
  await clickElement(cdp, findByTestId("ks-edge-sheet-leading"), "Open Edge Sheet (Leading)");
  await waitForCondition(
    cdp,
    "Edge Sheet (Leading) settled with presenter scale + blur",
    () => {
      const s = document.querySelector('[data-testid="ks-edge-sheet"]');
      const p = document.querySelector('[data-testid="ks-sheet-presenter"]');
      if (!s || !s.matches(":modal") || !p) return false;
      const sr = s.getBoundingClientRect();
      const cs = getComputedStyle(p);
      return Math.abs(sr.left) <= 8 && cs.filter.includes("blur(");
    }
  );
  await capturePng(cdp, qaDir, "desktop-04k-edge-sheet-leading-blur");
  const leadHandle = await evalJs(
    cdp,
    `(() => {
      const h = document.querySelector('[data-testid="ks-edge-sheet-handle"]');
      const hr = h.getBoundingClientRect();
      return { hx: hr.left + hr.width / 2, hy: hr.top + hr.height / 2 };
    })()`
  );
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: leadHandle.hx, y: leadHandle.hy, button: "none" });
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: leadHandle.hx, y: leadHandle.hy, button: "left", buttons: 1, clickCount: 1 });
  for (let i = 1; i <= 6; i++) {
    await cdp.send("Input.dispatchMouseEvent", {
      type: "mouseMoved",
      x: leadHandle.hx - (i * 260) / 6,
      y: leadHandle.hy,
      button: "left",
      buttons: 1,
    });
    await new Promise((r) => setTimeout(r, 20));
  }
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: leadHandle.hx - 260,
    y: leadHandle.hy,
    button: "left",
    buttons: 0,
    clickCount: 1,
  });
  await waitForCondition(
    cdp,
    "Leading Edge Sheet dismissed via horizontal leftward drag",
    () => !document.querySelector('[data-testid="ks-edge-sheet"]')
  );

  // 3. Top & Trailing edges + Escape close & focus restoration.
  await clickElement(cdp, findByTestId("ks-presenter-card"), "Restore Card Scale presenter preset");
  await clickElement(cdp, findByTestId("ks-edge-sheet-top"), "Open Edge Sheet (Top)");
  await waitForCondition(
    cdp,
    "Edge Sheet (Top) settled flush at top edge",
    () => {
      const s = document.querySelector('[data-testid="ks-edge-sheet"]');
      if (!s || !s.matches(":modal")) return false;
      return Math.abs(s.getBoundingClientRect().top) <= 8;
    }
  );
  await capturePng(cdp, qaDir, "desktop-04l-edge-sheet-top");
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(
    cdp,
    "Top Edge Sheet closed on Escape and restored focus",
    () => !document.querySelector('[data-testid="ks-edge-sheet"]') && document.activeElement?.getAttribute("data-testid") === "ks-edge-sheet-top"
  );

  await clickElement(cdp, findByTestId("ks-edge-sheet-trailing"), "Open Edge Sheet (Trailing)");
  await waitForCondition(
    cdp,
    "Edge Sheet (Trailing) settled flush at right edge",
    () => {
      const s = document.querySelector('[data-testid="ks-edge-sheet"]');
      if (!s || !s.matches(":modal")) return false;
      return Math.abs(s.getBoundingClientRect().right - window.innerWidth) <= 8;
    }
  );
  await clickElement(cdp, findByTestId("ks-edge-sheet-close"), "Close Trailing Edge Sheet");
  await waitForCondition(
    cdp,
    "Trailing Edge Sheet closed cleanly",
    () => !document.querySelector('[data-testid="ks-edge-sheet"]')
  );

  // 4. Liquid Glass Edge Sheet (`SheetVariant::Glass`).
  await clickElement(cdp, findByTestId("ks-edge-sheet-glass"), "Open Liquid Glass Edge Sheet");
  await waitForCondition(
    cdp,
    "Liquid Glass Edge Sheet settled in :modal top layer",
    () => {
      const s = document.querySelector('[data-testid="ks-edge-sheet"]');
      if (!s || !s.matches(":modal")) return false;
      return Math.abs(s.getBoundingClientRect().bottom - window.innerHeight) <= 8;
    }
  );
  await capturePng(cdp, qaDir, "desktop-04m-edge-sheet-glass");
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(
    cdp,
    "Liquid Glass Edge Sheet closed on Escape",
    () => !document.querySelector('[data-testid="ks-edge-sheet"]')
  );

  // 5. prefers-reduced-motion: no presenter scale/blur motion nausea.
  await cdp.send("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-reduced-motion", value: "reduce" }],
  });
  await clickElement(cdp, findByTestId("ks-edge-sheet-bottom"), "Open Edge Sheet under reduced motion");
  await waitForCondition(
    cdp,
    "Reduced-motion Edge Sheet open without presenter scale or blur",
    () => {
      const s = document.querySelector('[data-testid="ks-edge-sheet"]');
      const p = document.querySelector('[data-testid="ks-sheet-presenter"]');
      if (!s || !s.matches(":modal") || !p) return false;
      const cs = getComputedStyle(p);
      return cs.transform === "none" && cs.filter === "none";
    }
  );
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(
    cdp,
    "Reduced-motion Edge Sheet closed",
    () => !document.querySelector('[data-testid="ks-edge-sheet"]')
  );
  await cdp.send("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-reduced-motion", value: "no-preference" }],
  });

  // Top-Layer Portal Clip Escape: Popover + Modal Dialog declared inside `overflow: hidden` `ks-portal-clip-box`,
  // plus MANUAL Toast non-blocking behavior and shift-free modal scroll lock.
  await clickElement(cdp, findByTestId("ks-portal-clipped-popover-trigger"), "Open clipped top-layer Popover");
  await waitForCondition(
    cdp,
    "Clipped Popover open in top layer",
    () => Boolean(document.querySelector('[data-testid="ks-portal-clipped-popover-content"]')?.matches(":popover-open"))
  );
  await capturePng(cdp, qaDir, "desktop-04g-portal-clipped-popover");
  const clipPopCheck = await evalJs(
    cdp,
    `(() => {
      const box = document.querySelector('[data-testid="ks-portal-clip-box"]');
      const pop = document.querySelector('[data-testid="ks-portal-clipped-popover-content"]');
      const br = box.getBoundingClientRect();
      const pr = pop.getBoundingClientRect();
      const cs = getComputedStyle(box);
      const hitX = pr.left + pr.width / 2;
      const hitY = pr.bottom - 12;
      const hit = document.elementFromPoint(hitX, hitY);
      return {
        boxOverflowX: cs.overflowX,
        boxOverflowY: cs.overflowY,
        escapesClip: pr.bottom > br.bottom + 10 || pr.top < br.top - 10 || pr.right > br.right + 10,
        hitInPopover: Boolean(hit && pop.contains(hit)),
      };
    })()`
  );
  if (
    clipPopCheck.boxOverflowX !== "hidden" ||
    clipPopCheck.boxOverflowY !== "hidden" ||
    !clipPopCheck.escapesClip ||
    !clipPopCheck.hitInPopover
  ) {
    throw new Error(`Clipped Popover portal escape failed: ${JSON.stringify(clipPopCheck)}`);
  }
  await clickElement(cdp, findByTestId("ks-portal-clipped-popover-close"), "Close clipped Popover via escaped button");
  await waitForCondition(
    cdp,
    "Clipped Popover closed via escaped button",
    () => !document.querySelector('[data-testid="ks-portal-clipped-popover-content"]')?.matches(":popover-open")
  );

  // Clipped Modal Dialog: escapes `overflow: hidden` box, zero horizontal clientWidth shift, closes on Escape.
  const widthBeforeModal = await evalJs(cdp, `document.documentElement.clientWidth`);
  await clickElement(cdp, findByTestId("ks-portal-clipped-dialog-trigger"), "Open clipped top-layer Dialog");
  await waitForCondition(
    cdp,
    "Clipped Dialog open in :modal top layer",
    () => Boolean(document.querySelector('[data-testid="ks-portal-clipped-dialog"]')?.matches(":modal"))
  );
  await capturePng(cdp, qaDir, "desktop-04h-portal-clipped-dialog");
  const clipDlgCheck = await evalJs(
    cdp,
    `(() => {
      const box = document.querySelector('[data-testid="ks-portal-clip-box"]');
      const dlg = document.querySelector('[data-testid="ks-portal-clipped-dialog"]');
      const br = box.getBoundingClientRect();
      const dr = dlg.getBoundingClientRect();
      return {
        modal: dlg.matches(':modal'),
        clientWidth: document.documentElement.clientWidth,
        escapesClip: dr.right > br.right + 20 || dr.bottom > br.bottom + 20 || dr.top < br.top - 20,
      };
    })()`
  );
  if (!clipDlgCheck.modal || !clipDlgCheck.escapesClip || clipDlgCheck.clientWidth !== widthBeforeModal) {
    throw new Error(`Clipped Dialog portal/shift-free lock failed: ${JSON.stringify({ clipDlgCheck, widthBeforeModal })}`);
  }
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(
    cdp,
    "Clipped Dialog closed on Escape",
    () => !document.querySelector('[data-testid="ks-portal-clipped-dialog"]')
  );

  // MANUAL Toast: stays open on outside click and Escape.
  await clickElement(cdp, findByTestId("ks-portal-clipped-toast-trigger"), "Open MANUAL top-layer Toast");
  await waitForCondition(
    cdp,
    "MANUAL Toast open in :popover-open top layer",
    () => Boolean(document.querySelector('[data-testid="nv-toast-viewport"]')?.matches(":popover-open"))
  );
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: 10, y: 10, button: "left", clickCount: 1 });
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: 10, y: 10, button: "left", clickCount: 1 });
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await new Promise((r) => setTimeout(r, 60));
  const manualToastSurvived = await evalJs(
    cdp,
    `Boolean(document.querySelector('[data-testid="nv-toast-viewport"]')?.matches(':popover-open'))`
  );
  if (!manualToastSurvived) {
    throw new Error("MANUAL Toast must survive outside clicks and Escape");
  }
  await clickElement(cdp, findByTestId("ks-toast-clear"), "Clear MANUAL Toast");
  await waitForCondition(
    cdp,
    "MANUAL Toast cleared",
    () => !document.querySelector('[data-testid="nv-toast-viewport"]')
  );

  // Desktop Menu, Context Menu & System Tray card: Web honestly reports all-Off capabilities
  // and falls back to in-window controls without throwing errors.
  const desktopMenuCapsText = await evalJs(
    cdp,
    `(() => {
      const card = document.querySelector('[data-testid="ks-desktop-menu-card"]');
      const caps = document.querySelector('[data-testid="ks-desktop-menu-caps"]');
      if (card) card.scrollIntoView({ block: 'center' });
      return caps ? caps.textContent : '';
    })()`
  );
  for (const expected of ["App Menu: Off", "Window Menu: Off", "Context Menu: Off", "System Tray: Off"]) {
    if (!desktopMenuCapsText || !desktopMenuCapsText.includes(expected)) {
      throw new Error(`DesktopMenu Web capabilities check failed (missing "${expected}"): ${JSON.stringify(desktopMenuCapsText)}`);
    }
  }
  await clickElement(cdp, findByTestId("ks-desktop-menu-context"), "Click Desktop Context Menu fallback");
  await waitForCondition(
    cdp,
    "Desktop context menu fallback toast rendered",
    () => Boolean(document.querySelector('[data-testid="nv-toast-viewport"]')?.textContent?.includes("In-Window Context Fallback"))
  );
  await clickElement(
    cdp,
    `document.querySelector('[data-testid="nv-toast-viewport"] [aria-label="Dismiss notification"]')`,
    "Dismiss desktop context menu fallback toast"
  );
  await waitForCondition(
    cdp,
    "Desktop fallback toast dismissed cleanly",
    () => !document.querySelector('[data-testid="nv-toast-viewport"]')
  );

  await runContextMenuScrubSuite({ cdp, evalJs, waitForCondition, clickElement, qaDir });

  await runIslandToastsShowcase({ cdp, evalJs, waitForCondition, clickElement, qaDir });
}
