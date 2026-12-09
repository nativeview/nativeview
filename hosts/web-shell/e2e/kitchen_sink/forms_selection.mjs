import { runCoreControlsSuite } from "../controls/core.mjs";
import { runNativeControlsSuite } from "../controls/native.mjs";
import { capturePng, findByTestId, setViewport } from "./helpers.mjs";

/**
 * Section 2 & 3: Forms ARIA parity + Core/Native controls, and Selection & Dates
 * (Combobox, DatePicker, DateRangePicker top-layer popovers & ARIA).
 */
export async function runFormsAndSelectionSection({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  pressKey,
  qaDir,
}) {
  // =========================================================================
  // 2. Forms: live ARIA parity (aria-labelledby, aria-describedby, aria-checked)
  // =========================================================================
  await clickElement(cdp, findByTestId("ks-nav-forms"), "Navigate to Forms section");
  await waitForCondition(cdp, "Forms section mounted", () => Boolean(document.querySelector('[data-testid="section-forms"]')));
  await clickElement(cdp, findByTestId("ks-form-submit"), "Trigger Form validation error");
  await waitForCondition(cdp, "Email error displayed", () => Boolean(document.getElementById("ks-input-email-error")));
  await capturePng(cdp, qaDir, "desktop-02-forms");

  const formsAria = await evalJs(
    cdp,
    `(() => {
      const inp = document.querySelector('[data-testid="ks-input-email"]');
      const lblId = inp.getAttribute('aria-labelledby');
      const descId = inp.getAttribute('aria-describedby');
      const cb = document.querySelector('[data-testid="ks-checkbox-terms"]');
      const sw = document.querySelector('[data-testid="ks-switch-notifications"]');
      return {
        lblId,
        lblExists: Boolean(lblId && document.getElementById(lblId)),
        descId,
        descExists: Boolean(descId && document.getElementById(descId)),
        cbBefore: cb.getAttribute('aria-checked'),
        swBefore: sw.getAttribute('aria-checked'),
      };
    })()`
  );
  if (!formsAria.lblExists || !formsAria.descExists) {
    throw new Error(`Input ARIA ID references broken: ${JSON.stringify(formsAria)}`);
  }
  await clickElement(cdp, findByTestId("ks-checkbox-terms"), "Toggle Checkbox");
  await clickElement(cdp, findByTestId("ks-switch-notifications"), "Toggle Switch");
  await waitForCondition(
    cdp,
    "Checkbox & Switch aria-checked toggled",
    `() => {
      const cb = document.querySelector('[data-testid="ks-checkbox-terms"]');
      const sw = document.querySelector('[data-testid="ks-switch-notifications"]');
      return cb.getAttribute('aria-checked') !== ${JSON.stringify(formsAria.cbBefore)}
        && sw.getAttribute('aria-checked') !== ${JSON.stringify(formsAria.swBefore)};
    }`
  );
  await runCoreControlsSuite({ cdp, evalJs, waitForCondition, clickElement, pressKey });
  await capturePng(cdp, qaDir, "desktop-02b-core-controls");
  await runNativeControlsSuite({ cdp, evalJs, waitForCondition, clickElement, pressKey, setViewport, capturePng, qaDir });

  // =========================================================================
  // 3. Selection & Dates: Combobox + DatePicker anchored top-layer popovers & ARIA
  // =========================================================================
  await clickElement(cdp, findByTestId("ks-nav-selection"), "Navigate to Selection section");
  await waitForCondition(cdp, "Selection section mounted", () => Boolean(document.querySelector('[data-testid="section-selection"]')));
  await capturePng(cdp, qaDir, "desktop-03-selection");

  // Single-select closed Combobox MUST show the selected option's label before opening.
  const cbClosedVal = await evalJs(cdp, `document.querySelector('[data-testid="ks-combobox-single-input"]')?.value`);
  if (cbClosedVal !== "Rust (Native + WASM)") {
    throw new Error(`Expected closed single-select Combobox input value="Rust (Native + WASM)", got ${JSON.stringify(cbClosedVal)}`);
  }

  await clickElement(cdp, findByTestId("ks-combobox-single-input"), "Focus single Combobox");
  await waitForCondition(
    cdp,
    "Combobox listbox open in top layer",
    () => Boolean(document.querySelector('[data-testid="ks-combobox-single-listbox"]')?.matches(":popover-open"))
  );
  await capturePng(cdp, qaDir, "desktop-03a-combobox-open");
  const cbCheck = await evalJs(
    cdp,
    `(() => {
      const inp = document.querySelector('[data-testid="ks-combobox-single-input"]');
      const lb = document.querySelector('[data-testid="ks-combobox-single-listbox"]');
      const controls = inp.getAttribute('aria-controls');
      const activeDesc = inp.getAttribute('aria-activedescendant');
      const ir = inp.getBoundingClientRect();
      const lbr = lb.getBoundingClientRect();
      return {
        expanded: inp.getAttribute('aria-expanded'),
        controlsOk: Boolean(controls && document.getElementById(controls)),
        activeDescOk: Boolean(activeDesc && document.getElementById(activeDesc)),
        inViewport: lbr.left >= -1 && lbr.top >= -1 && lbr.right <= window.innerWidth + 1 && lbr.bottom <= window.innerHeight + 1,
        nearAnchor: Math.abs(lbr.top - ir.bottom) < 60 || Math.abs(ir.top - lbr.bottom) < 60,
        inpWidth: ir.width,
        lbWidth: lbr.width,
      };
    })()`
  );
  if (
    cbCheck.expanded !== "true" ||
    !cbCheck.controlsOk ||
    !cbCheck.activeDescOk ||
    !cbCheck.inViewport ||
    !cbCheck.nearAnchor ||
    cbCheck.lbWidth < cbCheck.inpWidth - 2
  ) {
    throw new Error(`Combobox top-layer/ARIA/width check failed: ${JSON.stringify(cbCheck)}`);
  }
  // Regression checks for `overlay_anchor.rs` (AUTO_SIZE popover):
  // (a) Scrolling inside the open listbox itself must preserve `scrollTop` and respect author `max-height`.
  // (b) Scrolling an ancestor container (`ks-main-scroll`) must reposition the popover to follow the anchor.
  // (c) Opening near the bottom viewport edge flips above the anchor on Pass 1 (`position-area: none`).
  const anchorScrollCheck = await evalJs(
    cdp,
    `(() => {
      const inp = document.querySelector('[data-testid="ks-combobox-single-input"]');
      const lb = document.querySelector('[data-testid="ks-combobox-single-listbox"]');
      const scroller = document.querySelector('[data-testid="ks-main-scroll"]');
      const prevMaxH = lb.style.maxHeight;
      // Force scrollable overflow inside the listbox and fire a capture-phase scroll event on it.
      lb.style.maxHeight = '90px';
      lb.scrollTop = 36;
      const beforeSelfScroll = lb.scrollTop;
      lb.dispatchEvent(new Event('scroll', { bubbles: false }));
      const afterSelfScroll = lb.scrollTop;
      const posArea = lb.style.positionArea || getComputedStyle(lb).positionArea;
      // Scroll ancestor container and confirm the open popover follows the anchor's top delta.
      const beforeTop = lb.getBoundingClientRect().top;
      const beforeAnchorTop = inp.getBoundingClientRect().top;
      const prevScrollTop = scroller.scrollTop;
      scroller.scrollTop = prevScrollTop + 60;
      scroller.dispatchEvent(new Event('scroll', { bubbles: false }));
      const afterTop = lb.getBoundingClientRect().top;
      const afterAnchorTop = inp.getBoundingClientRect().top;
      scroller.scrollTop = prevScrollTop;
      scroller.dispatchEvent(new Event('scroll', { bubbles: false }));
      lb.style.maxHeight = prevMaxH;
      return {
        beforeSelfScroll,
        afterSelfScroll,
        posArea,
        anchorDelta: afterAnchorTop - beforeAnchorTop,
        popoverDelta: afterTop - beforeTop,
      };
    })()`
  );
  if (
    anchorScrollCheck.beforeSelfScroll <= 0 ||
    Math.abs(anchorScrollCheck.afterSelfScroll - anchorScrollCheck.beforeSelfScroll) > 1 ||
    (Math.abs(anchorScrollCheck.anchorDelta) > 5 &&
      Math.abs(anchorScrollCheck.popoverDelta - anchorScrollCheck.anchorDelta) > 8)
  ) {
    throw new Error(`AUTO_SIZE overlay_anchor scroll/preservation check failed: ${JSON.stringify(anchorScrollCheck)}`);
  }
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(
    cdp,
    "Combobox closed on Escape",
    () => document.querySelector('[data-testid="ks-combobox-single-input"]')?.getAttribute("aria-expanded") === "false"
  );
  // Pass-1 bottom-edge flip: position the single Combobox input near the bottom of the viewport
  // BEFORE opening and assert the listbox flips above it immediately on Pass 1 inside the viewport.
  await evalJs(
    cdp,
    `(() => {
      const inp = document.querySelector('[data-testid="ks-combobox-single-input"]');
      const scroller = document.querySelector('[data-testid="ks-main-scroll"]');
      const r = inp.getBoundingClientRect();
      const targetTop = window.innerHeight - 60;
      scroller.scrollTop = Math.max(0, scroller.scrollTop + (r.top - targetTop));
    })()`
  );
  await evalJs(cdp, `document.querySelector('[data-testid="ks-combobox-single-input"]').click()`);
  await waitForCondition(
    cdp,
    "Combobox opened near viewport bottom",
    () => Boolean(document.querySelector('[data-testid="ks-combobox-single-listbox"]')?.matches(":popover-open"))
  );
  const pass1Flip = await evalJs(
    cdp,
    `(() => {
      const inp = document.querySelector('[data-testid="ks-combobox-single-input"]');
      const lb = document.querySelector('[data-testid="ks-combobox-single-listbox"]');
      const ir = inp.getBoundingClientRect();
      const lbr = lb.getBoundingClientRect();
      return {
        posArea: lb.style.positionArea,
        inViewport: lbr.top >= -1 && lbr.bottom <= window.innerHeight + 1,
        anchorNearBottom: ir.bottom > window.innerHeight - 120,
        flippedAbove: lbr.bottom <= ir.top + 4,
      };
    })()`
  );
  if (!pass1Flip.inViewport || (pass1Flip.anchorNearBottom && !pass1Flip.flippedAbove) || pass1Flip.posArea !== "none") {
    throw new Error(`Pass-1 AUTO_SIZE overlay_anchor flip check failed: ${JSON.stringify(pass1Flip)}`);
  }
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(
    cdp,
    "Combobox closed after Pass-1 flip check",
    () => document.querySelector('[data-testid="ks-combobox-single-input"]')?.getAttribute("aria-expanded") === "false"
  );
  // Click Combobox again -> reopens on 1st click, select "swift" option -> updates value & closes;
  // reopen and outside click light-dismisses cleanly.
  await clickElement(cdp, findByTestId("ks-combobox-single-input"), "Reopen Combobox on 1st click");
  await waitForCondition(
    cdp,
    "Combobox reopened on 1st click",
    () => Boolean(document.querySelector('[data-testid="ks-combobox-single-listbox"]')?.matches(":popover-open"))
  );
  await clickElement(cdp, findByTestId("ks-combobox-single-option-swift"), "Select Swift option in Combobox");
  await waitForCondition(
    cdp,
    "Combobox selected swift and closed",
    () =>
      document.querySelector('[data-testid="ks-combobox-single-input"]')?.getAttribute("aria-expanded") === "false" &&
      (document.querySelector('[data-testid="ks-combobox-single-value"]')?.textContent || "").includes("swift")
  );
  await clickElement(cdp, findByTestId("ks-combobox-single-input"), "Reopen Combobox for outside-click test");
  await waitForCondition(
    cdp,
    "Combobox reopened for outside-click test",
    () => Boolean(document.querySelector('[data-testid="ks-combobox-single-listbox"]')?.matches(":popover-open"))
  );
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: 10, y: 10, button: "left", clickCount: 1 });
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: 10, y: 10, button: "left", clickCount: 1 });
  await waitForCondition(
    cdp,
    "Combobox closed on outside click",
    () => document.querySelector('[data-testid="ks-combobox-single-input"]')?.getAttribute("aria-expanded") === "false"
  );

  // DatePicker: open in top layer, ArrowRight steps by +1 day (not +2), click day selects & closes,
  // reopen & outside-click light-dismisses.
  await clickElement(cdp, findByTestId("ks-date-picker-trigger"), "Open DatePicker");
  await waitForCondition(
    cdp,
    "DatePicker dialog open in top layer",
    () => Boolean(document.querySelector('[data-testid="ks-date-picker-dialog"]')?.matches(":popover-open"))
  );
  await capturePng(cdp, qaDir, "desktop-03b-datepicker-open");
  const dpFocusedBefore = await evalJs(
    cdp,
    `document.querySelector('[data-testid="ks-date-picker-grid"] [data-focused="true"]')?.getAttribute('data-date')`
  );
  await evalJs(cdp, `document.querySelector('[data-testid="ks-date-picker-grid"] [data-focused="true"]')?.focus()`);
  await pressKey(cdp, { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
  await waitForCondition(
    cdp,
    "DatePicker ArrowRight advanced focus by 1 day",
    `() => {
      const next = document.querySelector('[data-testid="ks-date-picker-grid"] [data-focused="true"]')?.getAttribute('data-date');
      return Boolean(next && next !== ${JSON.stringify(dpFocusedBefore)});
    }`
  );
  const dpFocusedAfter = await evalJs(
    cdp,
    `document.querySelector('[data-testid="ks-date-picker-grid"] [data-focused="true"]')?.getAttribute('data-date')`
  );
  const dayDelta = Math.round((Date.parse(dpFocusedAfter) - Date.parse(dpFocusedBefore)) / 86400000);
  if (dayDelta !== 1) {
    throw new Error(`Expected DatePicker ArrowRight to advance by 1 day, got ${dpFocusedBefore} -> ${dpFocusedAfter} (delta=${dayDelta})`);
  }
  // Click a day cell to select & close, then reopen and verify outside-click light-dismisses.
  await clickElement(cdp, findByTestId("ks-date-picker-cell-2026-11-18"), "Select DatePicker day");
  await waitForCondition(
    cdp,
    "DatePicker closed after day click",
    () => document.querySelector('[data-testid="ks-date-picker-trigger"]')?.getAttribute("aria-expanded") === "false"
  );
  await clickElement(cdp, findByTestId("ks-date-picker-trigger"), "Reopen DatePicker for outside-click test");
  await waitForCondition(
    cdp,
    "DatePicker reopened in top layer",
    () => Boolean(document.querySelector('[data-testid="ks-date-picker-dialog"]')?.matches(":popover-open"))
  );
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: 10, y: 10, button: "left", clickCount: 1 });
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: 10, y: 10, button: "left", clickCount: 1 });
  await waitForCondition(
    cdp,
    "DatePicker closed on outside click",
    () => document.querySelector('[data-testid="ks-date-picker-trigger"]')?.getAttribute("aria-expanded") === "false"
  );

  // DateRangePicker: 1st click sets anchor (stays open), 2nd click commits range & closes.
  await clickElement(cdp, findByTestId("ks-date-range-picker-trigger"), "Open DateRangePicker");
  await waitForCondition(
    cdp,
    "DateRangePicker dialog open in top layer",
    () => Boolean(document.querySelector('[data-testid="ks-date-range-picker-dialog"]')?.matches(":popover-open"))
  );
  await clickElement(cdp, findByTestId("ks-date-range-picker-cell-2026-11-10"), "Select DateRangePicker start");
  await new Promise((r) => setTimeout(r, 80));
  const drpStillOpen = await evalJs(
    cdp,
    `Boolean(document.querySelector('[data-testid="ks-date-range-picker-dialog"]')?.matches(':popover-open'))`
  );
  if (!drpStillOpen) {
    throw new Error("DateRangePicker must stay open after selecting the first anchor date");
  }
  await clickElement(cdp, findByTestId("ks-date-range-picker-cell-2026-11-14"), "Select DateRangePicker end");
  await waitForCondition(
    cdp,
    "DateRangePicker committed range and closed",
    () => document.querySelector('[data-testid="ks-date-range-picker-trigger"]')?.getAttribute("aria-expanded") === "false"
  );
}
