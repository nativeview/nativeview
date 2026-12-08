/**
 * Deep behavioral Chrome CDP E2E + Desktop (1280x840) / Mobile (390x844) screenshot QA suite
 * for `KitchenSinkApp` (`/?app=kitchen-sink&ws=off`).
 *
 * Called by `run.mjs` (Section 3) and optionally captures full section + overlay PNGs into
 * `process.env.NV_KS_QA_DIR` (e.g. `/tmp/ks-qa`) for visual inspection.
 */

import fs from "node:fs";
import path from "node:path";
import { runCoreControlsSuite } from "./core_controls.mjs";
import { runNativeControlsSuite } from "./native_controls.mjs";
import { runDynamicTypeBehavioralSuite } from "./dynamic_type_behavioral.mjs";
import { runForcedColorsBehavioralSuite } from "./forced_colors.mjs";
import { runContainerQuerySuite } from "./container_query.mjs";
import { runVectorSectionSuite } from "./vector_section.mjs";
import { runInspectorBehavioralSuite } from "./inspector_behavioral.mjs";

export async function setViewport(cdp, width, height, mobile = false) {
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width,
    height,
    deviceScaleFactor: mobile ? 2 : 1,
    mobile,
  });
  await new Promise((r) => setTimeout(r, 120));
}

export async function capturePng(cdp, qaDir, name) {
  if (!qaDir) return;
  fs.mkdirSync(qaDir, { recursive: true });
  await new Promise((r) => setTimeout(r, 120));
  const { data } = await cdp.send("Page.captureScreenshot", { format: "png" });
  fs.writeFileSync(path.join(qaDir, `${name}.png`), Buffer.from(data, "base64"));
}

async function getRect(evalJs, cdp, tid) {
  return evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="${tid}"]');
      if (!el) return null;
      el.scrollIntoView({ block: 'center', inline: 'nearest' });
      const r = el.getBoundingClientRect();
      return { left: r.left, top: r.top, right: r.right, bottom: r.bottom, width: r.width, height: r.height, cx: r.left + r.width / 2, cy: r.top + r.height / 2 };
    })()`
  );
}

async function getRawRect(evalJs, cdp, tid) {
  return evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="${tid}"]');
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { left: r.left, top: r.top, right: r.right, bottom: r.bottom, width: r.width, height: r.height, cx: r.left + r.width / 2, cy: r.top + r.height / 2 };
    })()`
  );
}

export async function runKitchenSinkBehavioralSuite({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  pressKey,
  qaDir = process.env.NV_KS_QA_DIR || "",
}) {
  const findByTestId = (tid) => `document.querySelector('#app [data-testid="${tid}"]')`;
  await setViewport(cdp, 1280, 840, false);

  // =========================================================================
  // 1. Overview: :hover / :active / :focus-visible / CursorKind
  // =========================================================================
  await capturePng(cdp, qaDir, "desktop-01-overview");

  // [INV:drag-drop-zero-idle-listeners]: Overview mounts zero drag sources or drop targets.
  const idleDragListeners = await evalJs(cdp, `window.__nvController?.has_any_drag_listeners()`);
  if (idleDragListeners !== false) {
    throw new Error(`Expected zero idle drag listeners on Overview, got ${JSON.stringify(idleDragListeners)}`);
  }

  const restBtn = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="ks-btn-primary"]');
      const dis = document.querySelector('[data-testid="ks-btn-disabled"]');
      el.scrollIntoView({ block: 'center' });
      const cs = getComputedStyle(el);
      const dcs = getComputedStyle(dis);
      const r = el.getBoundingClientRect();
      return { bg: cs.backgroundColor, border: cs.borderColor, cursor: cs.cursor, disCursor: dcs.cursor, cx: r.left + r.width / 2, cy: r.top + r.height / 2 };
    })()`
  );
  if (restBtn.cursor !== "pointer") {
    throw new Error(`Expected ks-btn-primary cursor=pointer, got ${restBtn.cursor}`);
  }
  if (restBtn.disCursor !== "not-allowed") {
    throw new Error(`Expected ks-btn-disabled cursor=not-allowed, got ${restBtn.disCursor}`);
  }

  // Hover Primary button -> backgroundColor MUST change.
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: restBtn.cx, y: restBtn.cy, button: "none" });
  await new Promise((r) => setTimeout(r, 80));
  const hoverBg = await evalJs(cdp, `getComputedStyle(document.querySelector('[data-testid="ks-btn-primary"]')).backgroundColor`);
  if (hoverBg === restBtn.bg) {
    throw new Error(`Expected :hover to change ks-btn-primary backgroundColor (${restBtn.bg} === ${hoverBg})`);
  }

  // Press Primary button -> :active backgroundColor must differ from both rest AND :hover;
  // mouse click must NOT leave :focus-visible.
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: restBtn.cx, y: restBtn.cy, button: "left", clickCount: 1 });
  await new Promise((r) => setTimeout(r, 60));
  const activeBg = await evalJs(cdp, `getComputedStyle(document.querySelector('[data-testid="ks-btn-primary"]')).backgroundColor`);
  if (activeBg === restBtn.bg || activeBg === hoverBg) {
    throw new Error(`Expected :active to differ from both rest (${restBtn.bg}) and :hover (${hoverBg}), got ${activeBg}`);
  }
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: restBtn.cx, y: restBtn.cy, button: "left", clickCount: 1 });
  await new Promise((r) => setTimeout(r, 60));
  const pointerFocusVisible = await evalJs(cdp, `document.querySelector('[data-testid="ks-btn-primary"]').matches(':focus-visible')`);
  if (pointerFocusVisible) {
    throw new Error("Mouse click on button must NOT trigger :focus-visible");
  }

  // Keyboard Tab -> next focusable control MUST match :focus-visible with 2px solid focus outline!
  await pressKey(cdp, { key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
  await new Promise((r) => setTimeout(r, 80));
  const tabFocusInfo = await evalJs(
    cdp,
    `(() => {
      const ae = document.activeElement;
      if (!ae) return null;
      const cs = getComputedStyle(ae);
      return {
        tag: ae.tagName,
        focusVisible: ae.matches(':focus-visible'),
        outlineWidth: cs.outlineWidth,
        outlineStyle: cs.outlineStyle,
      };
    })()`
  );
  if (
    !tabFocusInfo ||
    !tabFocusInfo.focusVisible ||
    tabFocusInfo.outlineWidth !== "2px" ||
    tabFocusInfo.outlineStyle !== "solid"
  ) {
    throw new Error(`Expected Tab key to activate :focus-visible with 2px solid outline, got ${JSON.stringify(tabFocusInfo)}`);
  }

  // =========================================================================
  // 1b. Tier-1 Focus Recovery, :focus-visible Input Parity & Declarative Shortcuts
  // =========================================================================
  // Mouse click on text input MUST match :focus-visible (W3C text-entry rule).
  await clickElement(cdp, findByTestId("ks-shortcut-input"), "Focus shortcut test input via mouse");
  const inputFocusVisible = await evalJs(
    cdp,
    `(() => {
      const inp = document.querySelector('[data-testid="ks-shortcut-input"]');
      return Boolean(inp && document.activeElement === inp && inp.matches(':focus-visible'));
    })()`
  );
  if (!inputFocusVisible) {
    throw new Error("Mouse click on text input must activate :focus-visible");
  }

  // Unmount focus recovery: focus Row 0 button via pointer then Tab to Row 1 so Row 1 has real
  // keyboard :focus-visible, then press Enter to remove Row 1 -> focus MUST land on Row 2 with
  // :focus-visible preserved; pressing Enter again removes last row -> recovers backward to Row 0!
  await clickElement(cdp, findByTestId("ks-recovery-remove-0"), "Focus Row 0 remove button");
  // Clicking Remove-0 removes Row 0, so reset first and Tab from Reset or focus Row 0 without activating.
  await clickElement(cdp, findByTestId("ks-recovery-reset"), "Reset recovery rows");
  await waitForCondition(
    cdp,
    "All 3 recovery rows restored",
    () =>
      Boolean(document.querySelector('[data-testid="ks-recovery-remove-0"]')) &&
      Boolean(document.querySelector('[data-testid="ks-recovery-remove-1"]')) &&
      Boolean(document.querySelector('[data-testid="ks-recovery-remove-2"]'))
  );
  // Move focus cleanly to Row 0 via JS focus(), then Tab once to Row 1 so Chromium grants real
  // keyboard :focus-visible to Row 1!
  await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="ks-recovery-remove-0"]');
      el.scrollIntoView({ block: 'center' });
      el.focus();
    })()`
  );
  await pressKey(cdp, { key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
  await waitForCondition(
    cdp,
    "Tab moved keyboard :focus-visible to ks-recovery-remove-1",
    () => {
      const ae = document.activeElement;
      return ae?.dataset?.testid === "ks-recovery-remove-1" && ae.matches(":focus-visible");
    }
  );
  await pressKey(cdp, { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
  await waitForCondition(
    cdp,
    "Removing focused Row 1 recovered focus to Row 2 with :focus-visible preserved",
    () => {
      const gone = !document.querySelector('[data-testid="ks-recovery-row-1"]');
      const ae = document.activeElement;
      return gone && ae !== document.body && ae?.dataset?.testid === "ks-recovery-remove-2" && ae.matches(":focus-visible");
    }
  );
  await pressKey(cdp, { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
  await waitForCondition(
    cdp,
    "Removing last focused Row 2 recovered focus backward to Row 0 with :focus-visible preserved",
    () => {
      const gone = !document.querySelector('[data-testid="ks-recovery-row-2"]');
      const ae = document.activeElement;
      return gone && ae !== document.body && ae?.dataset?.testid === "ks-recovery-remove-0" && ae.matches(":focus-visible");
    }
  );
  await clickElement(cdp, findByTestId("ks-recovery-reset"), "Restore recovery rows after unmount test");

  // Declarative Shortcuts: physical Cyrillic Cmd/Ctrl+K, bare `/` suppressed inside <input>,
  // open keep_mounted modal blocks background shortcuts, Escape closes & restores focus.
  const primaryMod = await evalJs(cdp, `/Mac|iPhone|iPad|iPod/i.test(navigator.platform) ? 4 : 2`);
  await waitForCondition(
    cdp,
    "Initial shortcut status is cmdk=0 slash=0",
    () => (document.querySelector('[data-testid="ks-shortcut-status"]')?.textContent || "").trim() === "cmdk=0 slash=0"
  );
  await pressKey(cdp, { key: "л", code: "KeyK", windowsVirtualKeyCode: 75, modifiers: primaryMod });
  await waitForCondition(
    cdp,
    "Cyrillic physical Primary+KeyK fired declarative shortcut",
    () => (document.querySelector('[data-testid="ks-shortcut-status"]')?.textContent || "").trim() === "cmdk=1 slash=0"
  );
  await pressKey(cdp, { key: "/", code: "Slash", windowsVirtualKeyCode: 191, text: "/" });
  await waitForCondition(
    cdp,
    "Bare / outside text input fired shortcut",
    () => (document.querySelector('[data-testid="ks-shortcut-status"]')?.textContent || "").trim() === "cmdk=1 slash=1"
  );
  await clickElement(cdp, findByTestId("ks-shortcut-input"), "Focus shortcut input for / suppression");
  await pressKey(cdp, { key: "/", code: "Slash", windowsVirtualKeyCode: 191, text: "/" });
  await new Promise((r) => setTimeout(r, 80));
  const inputSuppressed = await evalJs(
    cdp,
    `(() => ({
      status: (document.querySelector('[data-testid="ks-shortcut-status"]')?.textContent || '').trim(),
      val: document.querySelector('[data-testid="ks-shortcut-input"]')?.value || '',
    }))()`
  );
  if (inputSuppressed.status !== "cmdk=1 slash=1" || !inputSuppressed.val.includes("/")) {
    throw new Error(`Expected / inside <input> to suppress shortcut and type '/': ${JSON.stringify(inputSuppressed)}`);
  }

  // Open keep_mounted modal -> background Primary+KeyK blocked -> Escape closes & restores focus
  // -> closed keep_mounted modal no longer blocks Primary+KeyK!
  await clickElement(cdp, findByTestId("ks-shortcut-modal-open"), "Open scoped shortcut modal");
  await waitForCondition(
    cdp,
    "Scoped shortcut modal opened",
    () => Boolean(document.querySelector('[data-testid="ks-shortcut-modal"]')?.open)
  );
  await pressKey(cdp, { key: "л", code: "KeyK", windowsVirtualKeyCode: 75, modifiers: primaryMod });
  await new Promise((r) => setTimeout(r, 80));
  const blockedStatus = await evalJs(
    cdp,
    `(document.querySelector('[data-testid="ks-shortcut-status"]')?.textContent || '').trim()`
  );
  if (blockedStatus !== "cmdk=1 slash=1") {
    throw new Error(`Open modal shortcut barrier must block background Primary+KeyK, got ${blockedStatus}`);
  }
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(
    cdp,
    "Escape closed scoped modal and restored focus away from document.body",
    () => {
      const dlg = document.querySelector('[data-testid="ks-shortcut-modal"]');
      return Boolean(dlg && !dlg.open && document.activeElement !== document.body);
    }
  );
  await pressKey(cdp, { key: "л", code: "KeyK", windowsVirtualKeyCode: 75, modifiers: primaryMod });
  await waitForCondition(
    cdp,
    "Closed keep_mounted modal no longer blocks background Primary+KeyK",
    () => (document.querySelector('[data-testid="ks-shortcut-status"]')?.textContent || "").trim() === "cmdk=2 slash=1"
  );

  // A browser close the app has not heard of yet (Chromium fires `<dialog>` `close` only at the
  // next animation frame) must not block the next shortcut: close natively and press Primary+K
  // in ONE task, before that frame, deterministically.
  await clickElement(cdp, findByTestId("ks-shortcut-modal-open"), "Reopen scoped shortcut modal");
  await waitForCondition(
    cdp,
    "Scoped shortcut modal reopened",
    () => Boolean(document.querySelector('[data-testid="ks-shortcut-modal"]')?.open)
  );
  const sameTaskStatus = await evalJs(
    cdp,
    `(() => {
      const dlg = document.querySelector('[data-testid="ks-shortcut-modal"]');
      dlg.close();
      const apple = ${primaryMod === 4};
      (document.activeElement || document.body).dispatchEvent(new KeyboardEvent('keydown', {
        key: 'k', code: 'KeyK', keyCode: 75, metaKey: apple, ctrlKey: !apple,
        bubbles: true, cancelable: true,
      }));
      return (document.querySelector('[data-testid="ks-shortcut-status"]')?.textContent || '').trim();
    })()`
  );
  if (sameTaskStatus !== "cmdk=3 slash=1") {
    throw new Error(`Natively closed modal must release Primary+KeyK before its close event, got ${sameTaskStatus}`);
  }
  await new Promise((r) => setTimeout(r, 100));
  const afterCloseEvent = await evalJs(
    cdp,
    `(document.querySelector('[data-testid="ks-shortcut-status"]')?.textContent || '').trim()`
  );
  if (afterCloseEvent !== "cmdk=3 slash=1") {
    throw new Error(`The late native close event must not change shortcut state, got ${afterCloseEvent}`);
  }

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

  // =========================================================================
  // 4. Overlays: Popover, DropdownMenu, hover Tooltip, Modal Dialog, BottomSheet drag
  // =========================================================================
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

  // =========================================================================
  // 5. Layout & Virtualization: Tabs ARIA, SplitPane drag, VirtualList controlled scroll
  // =========================================================================
  await clickElement(cdp, findByTestId("ks-nav-layout"), "Navigate to Layout section");
  await waitForCondition(cdp, "Layout section mounted", () => Boolean(document.querySelector('[data-testid="section-layout"]')));
  await capturePng(cdp, qaDir, "desktop-05-layout");

  // Tabs ARIA parity
  const tabsAria = await evalJs(
    cdp,
    `(() => {
      const tab = document.querySelector('[data-testid="ks-tabs-tab-architecture"]');
      const controls = tab?.getAttribute('aria-controls');
      const panel = controls ? document.getElementById(controls) : null;
      const labelledBy = panel?.getAttribute('aria-labelledby');
      return {
        selected: tab?.getAttribute('aria-selected'),
        controlsOk: Boolean(panel),
        labelledByOk: Boolean(labelledBy && document.getElementById(labelledBy)),
      };
    })()`
  );
  if (tabsAria.selected !== "true" || !tabsAria.controlsOk || !tabsAria.labelledByOk) {
    throw new Error(`Tabs ARIA ID wiring failed: ${JSON.stringify(tabsAria)}`);
  }

  // SplitPane pointer-captured drag off-strip + no collapse on release!
  const spInfo = await evalJs(
    cdp,
    `(() => {
      const div = document.querySelector('[data-testid="ks-split-pane-divider"]');
      const pri = document.querySelector('[data-testid="ks-split-pane-primary"]');
      div.scrollIntoView({ block: 'center' });
      const dr = div.getBoundingClientRect();
      const pr = pri.getBoundingClientRect();
      return {
        cursor: getComputedStyle(div).cursor,
        dx: dr.left + dr.width / 2,
        dy: dr.top + dr.height / 2,
        w0: pr.width,
      };
    })()`
  );
  if (spInfo.cursor !== "col-resize") {
    throw new Error(`Expected SplitPane divider cursor=col-resize, got ${spInfo.cursor}`);
  }
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: spInfo.dx, y: spInfo.dy, button: "none" });
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: spInfo.dx, y: spInfo.dy, button: "left", buttons: 1, clickCount: 1 });
  for (let i = 1; i <= 5; i++) {
    await cdp.send("Input.dispatchMouseEvent", {
      type: "mouseMoved",
      x: spInfo.dx + (i * 90) / 5,
      y: spInfo.dy + 120, // deliberately far outside the divider strip!
      button: "left",
      buttons: 1,
    });
    await new Promise((r) => setTimeout(r, 15));
  }
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: spInfo.dx + 90,
    y: spInfo.dy + 120,
    button: "left",
    buttons: 0,
    clickCount: 1,
  });
  await new Promise((r) => setTimeout(r, 80));
  const spAfter = await evalJs(
    cdp,
    `(() => {
      const pri = document.querySelector('[data-testid="ks-split-pane-primary"]');
      return { w1: pri.getBoundingClientRect().width, collapsed: pri.getAttribute('data-collapsed') };
    })()`
  );
  if (spAfter.collapsed !== "false" || spAfter.w1 < spInfo.w0 + 60) {
    throw new Error(`SplitPane off-strip drag failed or collapsed on release: before=${spInfo.w0} after=${JSON.stringify(spAfter)}`);
  }

  await runContainerQuerySuite({ cdp, evalJs, waitForCondition, capturePng, qaDir });

  // VirtualList controlled scroll: Jump #500 -> wheel -> Jump #0 -> wheel -> repeat Jump #0!
  await clickElement(cdp, findByTestId("ks-vl-jump-500"), "VirtualList Jump #500");
  await waitForCondition(
    cdp,
    "VirtualList scrolled to Row #500 with scrollTop > 10000",
    () => {
      const vl = document.querySelector('[data-testid="ks-virtual-list"]');
      const row = document.querySelector('[data-testid="ks-virtual-list-row-500"]');
      return vl && vl.scrollTop > 10000 && Boolean(row);
    }
  );
  const vlAfter500 = await evalJs(
    cdp,
    `(() => {
      const vl = document.querySelector('[data-testid="ks-virtual-list"]');
      vl.scrollIntoView({ block: 'center' });
      const cs = getComputedStyle(vl);
      const r = vl.getBoundingClientRect();
      const row500 = document.querySelector('[data-testid="ks-virtual-list-row-500"]');
      return {
        scrollTop: vl.scrollTop,
        cx: r.left + r.width / 2,
        cy: r.top + r.height / 2,
        overscrollY: cs.overscrollBehaviorY,
        overflowAnchor: cs.overflowAnchor,
        row500RelTop: row500 ? row500.getBoundingClientRect().top - r.top : null,
      };
    })()`
  );
  if (vlAfter500.overscrollY !== "contain" || vlAfter500.overflowAnchor !== "none") {
    throw new Error(`Expected VirtualList CSS overscroll-behavior-y:contain & overflow-anchor:none, got ${JSON.stringify(vlAfter500)}`);
  }
  // Layer-2 prepend scroll anchoring: prepending 3 rows (+160px) keeps old row #500 (now #503)
  // visually pinned within <= 1.0px relative to the VirtualList viewport in live Chrome!
  await clickElement(cdp, findByTestId("ks-vl-prepend-3"), "VirtualList Prepend +3");
  await waitForCondition(
    cdp,
    "VirtualList shifted scrollTop by +160px and mounted row #503",
    `() => {
      const vl = document.querySelector('[data-testid="ks-virtual-list"]');
      const row503 = document.querySelector('[data-testid="ks-virtual-list-row-503"]');
      return vl && Boolean(row503) && vl.scrollTop >= ${vlAfter500.scrollTop + 150};
    }`
  );
  const vlAfterPrepend = await evalJs(
    cdp,
    `(() => {
      const vl = document.querySelector('[data-testid="ks-virtual-list"]');
      vl.scrollIntoView({ block: 'center' });
      const r = vl.getBoundingClientRect();
      const row503 = document.querySelector('[data-testid="ks-virtual-list-row-503"]');
      return {
        scrollTop: vl.scrollTop,
        cx: r.left + r.width / 2,
        cy: r.top + r.height / 2,
        row503RelTop: row503 ? row503.getBoundingClientRect().top - r.top : null,
      };
    })()`
  );
  const anchorDrift = Math.abs(vlAfterPrepend.row503RelTop - vlAfter500.row500RelTop);
  if (!(anchorDrift <= 1.0)) {
    throw new Error(`VirtualList prepend anchor drifted ${anchorDrift}px: before=${JSON.stringify(vlAfter500)} after=${JSON.stringify(vlAfterPrepend)}`);
  }
  vlAfter500.scrollTop = vlAfterPrepend.scrollTop;
  vlAfter500.cx = vlAfterPrepend.cx;
  vlAfter500.cy = vlAfterPrepend.cy;
  await capturePng(cdp, qaDir, "desktop-05b-virtuallist-500");

  // Real CDP compositor mouse scroll gesture moves VirtualList freely (zero snap-back / lock-in).
  // Uses `Input.synthesizeScrollGesture` (`mouse`) rather than raw `mouseWheel` which is a known
  // macOS `--headless=new` Chromium compositor-ack hang after screenshot captures.
  const vlX = Math.round(vlAfter500.cx);
  const vlY = Math.round(vlAfter500.cy);
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: vlX, y: vlY, button: "none" });
  await cdp.send("Input.synthesizeScrollGesture", {
    x: vlX,
    y: vlY,
    yDistance: -260,
    speed: 1200,
    gestureSourceType: "mouse",
  });
  await waitForCondition(
    cdp,
    "VirtualList moved freely under real wheel scroll",
    `() => document.querySelector('[data-testid="ks-virtual-list"]').scrollTop > ${vlAfter500.scrollTop + 80}`
  );

  // Jump #0 -> wheel down -> repeat Jump #0!
  await clickElement(cdp, findByTestId("ks-vl-jump-0"), "VirtualList Jump #0 (1st)");
  await waitForCondition(
    cdp,
    "VirtualList returned to scrollTop === 0",
    () => document.querySelector('[data-testid="ks-virtual-list"]')?.scrollTop === 0
  );
  const vlZero = await getRect(evalJs, cdp, "ks-virtual-list");
  const zX = Math.round(vlZero.cx);
  const zY = Math.round(vlZero.cy);
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: zX, y: zY, button: "none" });
  await cdp.send("Input.synthesizeScrollGesture", {
    x: zX,
    y: zY,
    yDistance: -300,
    speed: 1200,
    gestureSourceType: "mouse",
  });
  await waitForCondition(
    cdp,
    "VirtualList scrolled away from 0 under mouseWheel",
    () => (document.querySelector('[data-testid="ks-virtual-list"]')?.scrollTop || 0) > 100
  );
  await clickElement(cdp, findByTestId("ks-vl-jump-0"), "VirtualList Jump #0 (2nd repeat)");
  await waitForCondition(
    cdp,
    "VirtualList repeated Jump #0 returned to scrollTop === 0",
    () => document.querySelector('[data-testid="ks-virtual-list"]')?.scrollTop === 0
  );

  // Live Chrome `overscroll-behavior-y: contain` check: wheel-up at VirtualList scrollTop === 0
  // must NOT chain into the outer scrollable ancestor.
  const containBefore = await evalJs(
    cdp,
    `(() => {
      const vl = document.querySelector('[data-testid="ks-virtual-list"]');
      vl.scrollIntoView({ block: 'center' });
      let outer = vl.parentElement;
      while (outer && outer !== document.scrollingElement) {
        const cs = getComputedStyle(outer);
        if ((cs.overflowY === 'auto' || cs.overflowY === 'scroll') && outer.scrollHeight > outer.clientHeight + 20) {
          break;
        }
        outer = outer.parentElement;
      }
      if (!outer) outer = document.scrollingElement;
      if (outer.scrollTop < 120) outer.scrollTop = 120;
      const r = vl.getBoundingClientRect();
      return {
        outerScrollTop: outer.scrollTop,
        cx: r.left + r.width / 2,
        cy: r.top + r.height / 2,
      };
    })()`
  );
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseMoved",
    x: Math.round(containBefore.cx),
    y: Math.round(containBefore.cy),
    button: "none",
  });
  await cdp.send("Input.synthesizeScrollGesture", {
    x: Math.round(containBefore.cx),
    y: Math.round(containBefore.cy),
    yDistance: 240,
    speed: 1200,
    gestureSourceType: "mouse",
  });
  const containAfter = await evalJs(
    cdp,
    `(() => {
      const vl = document.querySelector('[data-testid="ks-virtual-list"]');
      let outer = vl.parentElement;
      while (outer && outer !== document.scrollingElement) {
        const cs = getComputedStyle(outer);
        if ((cs.overflowY === 'auto' || cs.overflowY === 'scroll') && outer.scrollHeight > outer.clientHeight + 20) {
          break;
        }
        outer = outer.parentElement;
      }
      if (!outer) outer = document.scrollingElement;
      return { outerScrollTop: outer.scrollTop, innerScrollTop: vl.scrollTop };
    })()`
  );
  if (Math.abs(containAfter.outerScrollTop - containBefore.outerScrollTop) > 1.0) {
    throw new Error(
      `VirtualList overscroll-behavior-y:contain leaked wheel-up to outer scroller: before=${JSON.stringify(containBefore)} after=${JSON.stringify(containAfter)}`
    );
  }

  // 5b. Drag & Drop: lazy listeners, internal reorder, nested-child dragleave, external OS multi-file drop
  const layoutDragAttached = await evalJs(
    cdp,
    `({
      any: window.__nvController?.has_any_drag_listeners(),
      src: window.__nvController?.has_drag_source_listeners(),
      dst: window.__nvController?.has_drop_target_listeners(),
    })`
  );
  if (!layoutDragAttached.any || !layoutDragAttached.src || !layoutDragAttached.dst) {
    throw new Error(`Expected lazy drag source & drop target listeners on Layout, got ${JSON.stringify(layoutDragAttached)}`);
  }

  // Internal drag Alpha -> slot-2 (Gamma): dragstart -> dragover (preventDefault + data-nv-drag-over) -> drop -> dragend
  const internalDragResult = await evalJs(
    cdp,
    `(() => {
      const src = document.querySelector('[data-testid="ks-drag-item-Alpha"]');
      const dst = document.querySelector('[data-testid="ks-drag-slot-2"]');
      if (!src || !dst) return { ok: false, reason: 'missing drag elements' };
      const dt = new DataTransfer();
      src.dispatchEvent(new DragEvent('dragstart', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 20, clientY: 20 }));
      const customMime = dt.getData('application/x-nv-ks-item');
      const overEv = new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 200, clientY: 20 });
      dst.dispatchEvent(overEv);
      const hasAttrDuringHover = dst.hasAttribute('data-nv-drag-over');
      const overPrevented = overEv.defaultPrevented;
      const dropEv = new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 200, clientY: 20 });
      dst.dispatchEvent(dropEv);
      const hasAttrAfterDrop = dst.hasAttribute('data-nv-drag-over');
      src.dispatchEvent(new DragEvent('dragend', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 200, clientY: 20 }));
      return { ok: true, customMime, hasAttrDuringHover, overPrevented, dropPrevented: dropEv.defaultPrevented, hasAttrAfterDrop };
    })()`
  );
  if (
    !internalDragResult.ok ||
    internalDragResult.customMime !== "Alpha" ||
    !internalDragResult.overPrevented ||
    !internalDragResult.hasAttrDuringHover ||
    !internalDragResult.dropPrevented ||
    internalDragResult.hasAttrAfterDrop
  ) {
    throw new Error(`Internal drag check failed: ${JSON.stringify(internalDragResult)}`);
  }
  await waitForCondition(
    cdp,
    "Internal drag reordered Alpha after Gamma",
    () => (document.querySelector('[data-testid="ks-drag-meta"]')?.textContent || "").includes("order=[Beta, Gamma, Alpha]")
  );

  // Cross-effect internal drag (Move Draggable -> Copy DropZone) + dragover miss clearing data-nv-drag-over
  const crossEffectResult = await evalJs(
    cdp,
    `(() => {
      const src = document.querySelector('[data-testid="ks-drag-item-Beta"]');
      const slot0 = document.querySelector('[data-testid="ks-drag-slot-0"]');
      const zone = document.querySelector('[data-testid="ks-file-drop-zone"]');
      const outside = document.querySelector('[data-testid="ks-drag-reset"]');
      if (!src || !slot0 || !zone || !outside) return { ok: false };
      const dt = new DataTransfer();
      src.dispatchEvent(new DragEvent('dragstart', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 20, clientY: 20 }));
      // Transition directly via dragenter from Move slot-0 -> Copy file drop zone.
      slot0.dispatchEvent(new DragEvent('dragenter', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 40, clientY: 20 }));
      const enteredSlot0 = slot0.hasAttribute('data-nv-drag-over');
      zone.dispatchEvent(new DragEvent('dragenter', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 100, clientY: 100 }));
      const slot0ClearedOnTransition = !slot0.hasAttribute('data-nv-drag-over');
      const attrOnZone = zone.hasAttribute('data-nv-drag-over');
      // Moving dragover onto a non-drop element must clear stale data-nv-drag-over.
      outside.dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 10, clientY: 10 }));
      const clearedOnMiss = !zone.hasAttribute('data-nv-drag-over');
      // Re-enter and drop onto Copy zone.
      zone.dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 100, clientY: 100 }));
      const dropEv = new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 100, clientY: 100 });
      zone.dispatchEvent(dropEv);
      src.dispatchEvent(new DragEvent('dragend', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 100, clientY: 100 }));
      return { ok: true, enteredSlot0, slot0ClearedOnTransition, attrOnZone, clearedOnMiss, dropPrevented: dropEv.defaultPrevented };
    })()`
  );
  if (
    !crossEffectResult.ok ||
    !crossEffectResult.enteredSlot0 ||
    !crossEffectResult.slot0ClearedOnTransition ||
    !crossEffectResult.attrOnZone ||
    !crossEffectResult.clearedOnMiss ||
    !crossEffectResult.dropPrevented
  ) {
    throw new Error(`Cross-effect / dragover-miss check failed: ${JSON.stringify(crossEffectResult)}`);
  }
  await waitForCondition(
    cdp,
    "Move Draggable dropped onto Copy DropZone",
    () => (document.querySelector('[data-testid="ks-drop-status"]')?.textContent || "").includes("Dropped: Beta")
  );
  // Reset counters before the nested-child external drop check (`leaves=0`).
  await clickElement(cdp, findByTestId("ks-drag-reset"), "Reset drag showcase after cross-effect test");
  await waitForCondition(
    cdp,
    "Drag showcase reset leaves=0",
    () => (document.querySelector('[data-testid="ks-drag-meta"]')?.textContent || "").includes("leaves=0")
  );

  // Nested-child hover check: entering child label & leaving zone with relatedTarget=child MUST NOT flicker or emit dragleave
  const nestedHoverResult = await evalJs(
    cdp,
    `(() => {
      const zone = document.querySelector('[data-testid="ks-file-drop-zone"]');
      const child = document.querySelector('[data-testid="ks-file-drop-child-label"]');
      const dt = new DataTransfer();
      dt.items.add(new File(['hello'], 'demo.txt', { type: 'text/plain' }));
      dt.items.add(new File(['{}'], 'meta.json', { type: 'application/json' }));
      zone.dispatchEvent(new DragEvent('dragenter', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 100, clientY: 100 }));
      const enteredAttr = zone.hasAttribute('data-nv-drag-over');
      child.dispatchEvent(new DragEvent('dragenter', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 105, clientY: 105 }));
      zone.dispatchEvent(new DragEvent('dragleave', { bubbles: true, cancelable: true, dataTransfer: dt, relatedTarget: child, clientX: 105, clientY: 105 }));
      const retainedAttr = zone.hasAttribute('data-nv-drag-over');
      const overEv = new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 105, clientY: 105 });
      child.dispatchEvent(overEv);
      const dropEv = new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 105, clientY: 105 });
      child.dispatchEvent(dropEv);
      const clearedAttr = !zone.hasAttribute('data-nv-drag-over');
      return { enteredAttr, retainedAttr, overPrevented: overEv.defaultPrevented, dropPrevented: dropEv.defaultPrevented, clearedAttr };
    })()`
  );
  if (
    !nestedHoverResult.enteredAttr ||
    !nestedHoverResult.retainedAttr ||
    !nestedHoverResult.overPrevented ||
    !nestedHoverResult.dropPrevented ||
    !nestedHoverResult.clearedAttr
  ) {
    throw new Error(`External multi-file / nested-child drop check failed: ${JSON.stringify(nestedHoverResult)}`);
  }
  await waitForCondition(
    cdp,
    "External multi-file drop rendered metadata with 0 spurious leaves",
    () => {
      const status = document.querySelector('[data-testid="ks-drop-status"]')?.textContent || "";
      const meta = document.querySelector('[data-testid="ks-drag-meta"]')?.textContent || "";
      return (
        status.includes("Files[2]:") &&
        status.includes("demo.txt (5B, text/plain)") &&
        status.includes("meta.json (2B, application/json)") &&
        meta.includes("kind=external") &&
        meta.includes("leaves=0")
      );
    }
  );
  // Read sandboxed File handle bytes back via WebAppController.read_dropped_file(handleId)
  const droppedRead = await evalJs(
    cdp,
    `(async () => {
      const meta = document.querySelector('[data-testid="ks-drag-meta"]')?.textContent || "";
      const m = meta.match(/handles=\\[([^\\]]+)\\]/);
      if (!m) return { ok: false, reason: 'missing handles in ' + meta };
      const handles = m[1].split(',').map((s) => s.trim()).filter(Boolean);
      if (handles.length !== 2) return { ok: false, reason: 'expected 2 handles, got ' + handles.length };
      const bytes0 = await window.__nvController.read_dropped_file(BigInt(handles[0]));
      const bytes1 = await window.__nvController.read_dropped_file(BigInt(handles[1]));
      const dec = new TextDecoder();
      return {
        ok: true,
        count: window.__nvController.dropped_file_count(),
        text0: dec.decode(bytes0),
        text1: dec.decode(bytes1),
      };
    })()`
  );
  if (!droppedRead.ok || droppedRead.text0 !== "hello" || droppedRead.text1 !== "{}" || droppedRead.count < 2) {
    throw new Error(`Sandboxed read_dropped_file check failed: ${JSON.stringify(droppedRead)}`);
  }

  // =========================================================================
  // 6. Motion & Responsive Mobile (390x844) QA & zero horizontal overflow
  // =========================================================================
  await clickElement(cdp, findByTestId("ks-nav-motion"), "Navigate to Motion section");
  await waitForCondition(cdp, "Motion section mounted", () => Boolean(document.querySelector('[data-testid="section-motion"]')));
  await capturePng(cdp, qaDir, "desktop-06-motion");

  // 6b. Vector Graphics (`nv.svg` inline <svg>), then back to Motion for the checks below.
  await runVectorSectionSuite({ cdp, evalJs, waitForCondition, clickElement, qaDir });
  await clickElement(cdp, findByTestId("ks-nav-motion"), "Back to Motion section");
  await waitForCondition(cdp, "Motion section remounted", () => Boolean(document.querySelector('[data-testid="section-motion"]')));

  // [INV:drag-drop-zero-idle-listeners]: Leaving Layout detaches every drag listener cleanly.
  const postLayoutDragListeners = await evalJs(cdp, `window.__nvController?.has_any_drag_listeners()`);
  if (postLayoutDragListeners !== false) {
    throw new Error(`Expected drag listeners to detach after leaving Layout, got ${JSON.stringify(postLayoutDragListeners)}`);
  }

  // Responsive Mobile (390x844) behavioral + zero-overflow + SplitPane + Dialog/BottomSheet
  // checks run UNCONDITIONALLY (only `capturePng` is gated on `qaDir`).
  await setViewport(cdp, 390, 844, true);
  for (const [navTid, secTid, shot] of [
    ["ks-mobile-tab-overview", "section-overview", "mobile-01-overview"],
    ["ks-mobile-tab-forms", "section-forms", "mobile-02-forms"],
    ["ks-mobile-tab-selection", "section-selection", "mobile-03-selection"],
    ["ks-mobile-tab-overlays", "section-overlays", "mobile-04-overlays"],
    ["ks-mobile-tab-layout", "section-layout", "mobile-05-layout"],
    ["ks-mobile-tab-motion", "section-motion", "mobile-06-motion"],
    ["ks-mobile-tab-vector", "section-vector", "mobile-07-vector"],
  ]) {
    await clickElement(cdp, findByTestId(navTid), `Mobile nav ${navTid}`);
    await waitForCondition(cdp, `Mobile ${secTid} mounted`, `() => Boolean(document.querySelector('[data-testid="${secTid}"]'))`);
    await capturePng(cdp, qaDir, shot);
    const ov = await evalJs(cdp, `({ sw: document.documentElement.scrollWidth, iw: window.innerWidth })`);
    if (ov.sw > ov.iw + 2) {
      throw new Error(`Mobile horizontal overflow in ${shot}: scrollWidth=${ov.sw} > innerWidth=${ov.iw}`);
    }
    if (secTid === "section-layout") {
      const mobileSp = await evalJs(
        cdp,
        `(() => {
          const root = document.querySelector('[data-testid="ks-split-pane"]');
          const pri = document.querySelector('[data-testid="ks-split-pane-primary"]');
          const sec = document.querySelector('[data-testid="ks-split-pane-secondary"]');
          const cqSize = document.querySelector('[data-testid="ks-cq-size"]');
          if (!root || !pri || !sec) return null;
          const rr = root.getBoundingClientRect();
          const pr = pri.getBoundingClientRect();
          const sr = sec.getBoundingClientRect();
          const cqr = cqSize ? cqSize.getBoundingClientRect() : null;
          return {
            rootRight: rr.right,
            priWidth: pr.width,
            priRight: pr.right,
            secWidth: sr.width,
            secRight: sr.right,
            cqSizeRight: cqr ? cqr.right : 0,
            iw: window.innerWidth,
            rootOverflow: root.scrollWidth > root.clientWidth + 2,
          };
        })()`
      );
      if (
        !mobileSp ||
        mobileSp.priWidth < 60 ||
        mobileSp.secWidth < 60 ||
        mobileSp.secRight > mobileSp.iw + 2 ||
        mobileSp.cqSizeRight > mobileSp.priRight + 1 ||
        mobileSp.rootOverflow
      ) {
        throw new Error(`Mobile SplitPane clipping/overflow detected: ${JSON.stringify(mobileSp)}`);
      }
    }
    if (secTid === "section-forms") {
      // Mobile (390x844) Forms interaction:
      // 1. Assert freshly-mounted initial state BEFORE clicking reset (Clean + Needs Fix, zero premature errors).
      const initialForm = await evalJs(
        cdp,
        `(() => {
          const card = document.querySelector('[data-testid="ks-form-card"]')?.textContent || "";
          return {
            clean: card.includes("Clean"),
            needsFix: card.includes("Needs Fix"),
            emailErr: Boolean(document.getElementById("ks-input-email-error")),
            status: Boolean(document.querySelector('[data-testid="ks-form-status"]')),
          };
        })()`
      );
      if (!initialForm.clean || !initialForm.needsFix || initialForm.emailErr || initialForm.status) {
        throw new Error(`Initial mobile Forms state wrong before reset: ${JSON.stringify(initialForm)}`);
      }
      // 2. Blur on empty email triggers `on_blur` touch -> reveals email error without submit banner.
      await clickElement(cdp, findByTestId("ks-input-email"), "Mobile focus email for on_blur");
      await evalJs(cdp, `document.querySelector('[data-testid="ks-input-email"]')?.blur()`);
      await waitForCondition(
        cdp,
        "Mobile email on_blur revealed error",
        () => Boolean(document.getElementById("ks-input-email-error"))
      );
      // 3. Pressing Enter inside email triggers `on_submit` -> surfaces role=status banner.
      await clickElement(cdp, findByTestId("ks-input-email"), "Mobile focus email for Enter on_submit");
      await pressKey(cdp, { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
      await waitForCondition(
        cdp,
        "Mobile form Enter on_submit revealed role=status banner",
        () => {
          const st = document.querySelector('[data-testid="ks-form-status"]');
          return Boolean(
            document.getElementById("ks-input-email-error") &&
              st &&
              st.getAttribute("role") === "status" &&
              (st.textContent || "").includes("first: email")
          );
        }
      );
      await clickElement(cdp, findByTestId("ks-form-fill-valid"), "Mobile Fill Sample");
      await waitForCondition(
        cdp,
        "Mobile form shows Valid after Fill Sample",
        () => (document.querySelector('[data-testid="ks-form-card"]')?.textContent || "").includes("Valid")
      );
      await clickElement(cdp, findByTestId("ks-form-submit"), "Mobile submit valid form");
      await waitForCondition(
        cdp,
        "Mobile form submitted cleanly",
        () =>
          (document.querySelector('[data-testid="ks-form-status"]')?.textContent || "").includes(
            "Form validated and submitted cleanly!"
          )
      );
      await clickElement(cdp, findByTestId("ks-form-reset"), "Mobile reset form after submit");
      await waitForCondition(
        cdp,
        "Mobile form returned to Clean + Needs Fix after reset",
        () => {
          const card = document.querySelector('[data-testid="ks-form-card"]')?.textContent || "";
          return card.includes("Clean") && card.includes("Needs Fix") && !document.querySelector('[data-testid="ks-form-status"]');
        }
      );
      const mobileAutofill = await evalJs(
        cdp,
        `(() => {
          const ids = ["ks-input-cc-number", "ks-input-cc-exp", "ks-input-cc-csc"];
          const rects = ids.map((id) => {
            const el = document.querySelector('[data-testid="' + id + '"]');
            const r = el?.getBoundingClientRect();
            return r ? { id, left: r.left, right: r.right, width: r.width } : null;
          });
          return {
            rects,
            searchLabel: document.querySelector('[data-testid="ks-search-input"]')?.getAttribute('aria-label') || '',
            inspectorLabel: document.querySelector('[data-testid="ks-inspector-toggle"]')?.getAttribute('aria-label') || '',
          };
        })()`
      );
      if (
        mobileAutofill.rects.some((r) => !r || r.left < -1 || r.right > 391 || r.width < 80) ||
        mobileAutofill.searchLabel !== "Filter gallery components" ||
        mobileAutofill.inspectorLabel !== "Toggle visual layout inspector"
      ) {
        throw new Error(`Mobile autofill/a11y check failed: ${JSON.stringify(mobileAutofill)}`);
      }
      // Appearance polarity switch on mobile: Light vs Dark explicitly compared (independent of host OS default).
      await clickElement(cdp, findByTestId("ks-theme-toggle"), "Mobile theme Auto -> Light");
      await waitForCondition(
        cdp,
        "Mobile theme switched to Light",
        () => (document.querySelector('[data-testid="ks-theme-toggle"]')?.textContent || "").includes("Theme: Light")
      );
      const bgLight = await evalJs(
        cdp,
        `getComputedStyle(document.querySelector('[data-testid="kitchen-sink-root"]')).backgroundColor`
      );
      await clickElement(cdp, findByTestId("ks-theme-toggle"), "Mobile theme Light -> Dark");
      await waitForCondition(
        cdp,
        "Mobile theme switched to Dark",
        () => (document.querySelector('[data-testid="ks-theme-toggle"]')?.textContent || "").includes("Theme: Dark")
      );
      const bgDark = await evalJs(
        cdp,
        `getComputedStyle(document.querySelector('[data-testid="kitchen-sink-root"]')).backgroundColor`
      );
      await clickElement(cdp, findByTestId("ks-theme-toggle"), "Mobile theme Dark -> Auto");
      await waitForCondition(
        cdp,
        "Mobile theme restored to Auto",
        () => (document.querySelector('[data-testid="ks-theme-toggle"]')?.textContent || "").includes("Theme: Auto")
      );
      if (bgLight === bgDark) {
        throw new Error(`Expected Theme: Light background (${bgLight}) to differ from Theme: Dark (${bgDark})`);
      }
    }
  }
  // Verify mobile open Dialog & BottomSheet cleanly!
  await clickElement(cdp, findByTestId("ks-mobile-tab-overlays"), "Mobile nav Overlays for Dialog/Sheet");
  await waitForCondition(cdp, "Mobile overlays mounted", () => Boolean(document.querySelector('[data-testid="section-overlays"]')));
  await clickElement(cdp, findByTestId("ks-open-dialog"), "Mobile open Dialog");
  await waitForCondition(cdp, "Mobile Dialog open", () => Boolean(document.querySelector('[data-testid="ks-dialog"]')?.matches(":modal")));
  const mobileDlgRect = await evalJs(
    cdp,
    `(() => { const r = document.querySelector('[data-testid="ks-dialog"]')?.getBoundingClientRect(); return r ? { left: r.left, right: r.right, top: r.top, bottom: r.bottom } : null; })()`
  );
  if (!mobileDlgRect || mobileDlgRect.left < -1 || mobileDlgRect.right > 391 || mobileDlgRect.top < -1 || mobileDlgRect.bottom > 845) {
    throw new Error(`Mobile Dialog exceeds 390x844 viewport: ${JSON.stringify(mobileDlgRect)}`);
  }
  await capturePng(cdp, qaDir, "mobile-04b-dialog-open");
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(cdp, "Mobile Dialog closed", () => !document.querySelector('[data-testid="ks-dialog"]'));

  await clickElement(cdp, findByTestId("ks-sheet-half"), "Mobile open BottomSheet");
  await waitForCondition(cdp, "Mobile BottomSheet open", () => Boolean(document.querySelector('[data-testid="ks-bottom-sheet"]')?.matches(":modal")));
  const mobileSheetRect = await evalJs(
    cdp,
    `(() => { const r = document.querySelector('[data-testid="ks-bottom-sheet"]')?.getBoundingClientRect(); return r ? { left: r.left, right: r.right, top: r.top, bottom: r.bottom } : null; })()`
  );
  if (!mobileSheetRect || mobileSheetRect.left < -1 || mobileSheetRect.right > 391 || mobileSheetRect.bottom > 845) {
    throw new Error(`Mobile BottomSheet exceeds 390x844 viewport: ${JSON.stringify(mobileSheetRect)}`);
  }
  await capturePng(cdp, qaDir, "mobile-04c-bottomsheet-open");
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(cdp, "Mobile BottomSheet closed", () => !document.querySelector('[data-testid="ks-bottom-sheet"]'));

  await setViewport(cdp, 1280, 840, false);

  // =========================================================================
  // 6b. Dynamic Type 100%-300% Switcher, Live Browser Font Scale & Reflow QA
  // =========================================================================
  await runDynamicTypeBehavioralSuite({
    cdp,
    evalJs,
    waitForCondition,
    clickElement,
    setViewport,
    capturePng,
    qaDir,
  });

  // =========================================================================
  // 6c. Windows Forced Colors & Zero-Jump Border Reservation QA
  // =========================================================================
  await runForcedColorsBehavioralSuite({
    cdp,
    evalJs,
    waitForCondition,
    clickElement,
    pressKey,
    capturePng,
    qaDir,
  });

  // =========================================================================
  // 7. Live Visual Layout & Recomposition Overlay Inspector (ShadowRoot)
  // =========================================================================
  await runInspectorBehavioralSuite({
    cdp,
    evalJs,
    waitForCondition,
    clickElement,
    pressKey,
  });
}
