import { capturePng, findByTestId, getRawRect, getRect } from "./helpers.mjs";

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
    "BottomSheet open in :modal top layer",
    () => Boolean(document.querySelector('[data-testid="ks-bottom-sheet"]')?.matches(":modal"))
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
}
