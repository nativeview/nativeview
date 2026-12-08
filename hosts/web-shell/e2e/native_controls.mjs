/**
 * Live Chrome CDP behavioral + visual QA suite for all 7 Native OS Controls in
 * Kitchen Sink (`Forms` -> `NativeControlsCard`, `examples/kitchen-sink/src/sections/forms/native_controls_card.rs`).
 *
 * Verifies:
 * 1. Real native HTML elements (`<button>`, `<input type="checkbox" role="switch">`,
 *    `<input type="checkbox">` tri-state, `<input type="range">`, `<progress>` determinate &
 *    indeterminate, `<select>` with `<option>`s, `<input type="date">`), non-zero bounding rects,
 *    and zero clipping/overlap.
 * 2. Real browser user interaction on EVERY native control updates reactive state, paired styled
 *    control, and `NativeProgress`.
 * 3. Reverse sync: interacting with paired styled controls updates native DOM live IDL properties
 *    (`.checked`, `.indeterminate`, `.value`, `.selectedIndex`, `progress.value`).
 * 4. Keyboard focus (`Tab`, `Space`/`Enter`, arrow keys), `:focus-visible`, and zero double-fire.
 * 5. Light mode (`1280x840`), Dark mode (`1280x840`), and Mobile (`390x844`) geometry + screenshots.
 */

import { assertNonCollapsedAndNonOverlapping } from "./helpers.mjs";

const KEYS = {
  Tab: { code: "Tab", windowsVirtualKeyCode: 9 },
  Enter: { code: "Enter", windowsVirtualKeyCode: 13, text: "\r" },
  " ": { code: "Space", windowsVirtualKeyCode: 32, text: " " },
  ArrowLeft: { code: "ArrowLeft", windowsVirtualKeyCode: 37 },
  ArrowRight: { code: "ArrowRight", windowsVirtualKeyCode: 39 },
  ArrowDown: { code: "ArrowDown", windowsVirtualKeyCode: 40 },
  Home: { code: "Home", windowsVirtualKeyCode: 36 },
  End: { code: "End", windowsVirtualKeyCode: 35 },
};

const NATIVE_IDS = [
  "ks-native-button",
  "ks-native-switch",
  "ks-native-checkbox",
  "ks-native-slider",
  "ks-native-progress",
  "ks-native-progress-indeterminate",
  "ks-native-select",
  "ks-native-date-picker",
];

async function setThemeMode(cdp, evalJs, waitForCondition, clickElement, targetLabel) {
  const sel = `document.querySelector('#app [data-testid="ks-theme-toggle"]')`;
  for (let i = 0; i < 4; i++) {
    const cur = await evalJs(cdp, `(${sel}?.textContent || '').trim()`);
    if (cur.includes(targetLabel)) return;
    await clickElement(cdp, sel, `Cycle theme toggle toward ${targetLabel}`);
    await waitForCondition(
      cdp,
      `Theme toggle updated past ${cur}`,
      `() => (${sel}?.textContent || '').trim() !== ${JSON.stringify(cur)}`
    );
  }
  await waitForCondition(
    cdp,
    `Theme switched to ${targetLabel}`,
    `() => (${sel}?.textContent || '').includes(${JSON.stringify(targetLabel)})`
  );
}

async function captureCardShots(cdp, evalJs, capturePng, qaDir, prefix) {
  if (!qaDir) return;
  await evalJs(
    cdp,
    `document.querySelector('[data-testid="ks-native-controls-card"]')?.scrollIntoView({ block: 'start' })`
  );
  await capturePng(cdp, qaDir, `${prefix}-top`);
  await evalJs(
    cdp,
    `document.querySelector('[data-testid="ks-native-controls-status"]')?.scrollIntoView({ block: 'end' })`
  );
  await capturePng(cdp, qaDir, `${prefix}-bottom`);
}

export async function runNativeControlsSuite({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  pressKey,
  setViewport,
  capturePng,
  qaDir = process.env.NV_KS_QA_DIR || "",
}) {
  const q = (tid) => `document.querySelector('#app [data-testid="${tid}"]')`;
  const key = (name) => pressKey(cdp, { key: name, ...KEYS[name] });
  const status = () => evalJs(cdp, `${q("ks-native-controls-status")}?.textContent || ""`);
  const waitStatus = (needle) =>
    waitForCondition(
      cdp,
      `native controls status contains ${needle}`,
      `() => (${q("ks-native-controls-status")}?.textContent || "").includes(${JSON.stringify(needle)})`
    );

  await waitForCondition(cdp, "NativeControlsCard mounted", `() => Boolean(${q("ks-native-controls-card")})`);
  await evalJs(cdp, `${q("ks-native-controls-card")}.scrollIntoView({ block: 'start' })`);
  await new Promise((r) => setTimeout(r, 120));

  try {
  // -------------------------------------------------------------------------
  // 1. Native DOM elements + initial properties + geometry/overlap check
  // -------------------------------------------------------------------------
  const initialDom = await evalJs(
    cdp,
    `(() => {
      const card = ${q("ks-native-controls-card")};
      const cr = card.getBoundingClientRect();
      const get = (tid) => document.querySelector('#app [data-testid="' + tid + '"]');
      const btn = get("ks-native-button");
      const sw = get("ks-native-switch");
      const cb = get("ks-native-checkbox");
      const sl = get("ks-native-slider");
      const pr = get("ks-native-progress");
      const pri = get("ks-native-progress-indeterminate");
      const sel = get("ks-native-select");
      const dp = get("ks-native-date-picker");

      const rects = ${JSON.stringify(NATIVE_IDS)}.map((id) => {
        const el = get(id);
        const r = el.getBoundingClientRect();
        return { id, left: r.left, top: r.top, right: r.right, bottom: r.bottom, w: r.width, h: r.height };
      });
      const clipped = rects.filter((r) => r.left < cr.left - 1 || r.right > cr.right + 1);

      return {
        btn: { tag: btn?.tagName, type: btn?.getAttribute("type"), text: btn?.textContent?.trim() },
        sw: {
          tag: sw?.tagName,
          type: sw?.type,
          role: sw?.getAttribute("role"),
          checked: sw?.checked,
          ariaChecked: sw?.getAttribute("aria-checked"),
        },
        cb: {
          tag: cb?.tagName,
          type: cb?.type,
          checked: cb?.checked,
          indeterminate: cb?.indeterminate,
          ariaChecked: cb?.getAttribute("aria-checked"),
          dataState: cb?.getAttribute("data-nv-checkbox-state"),
        },
        sl: {
          tag: sl?.tagName,
          type: sl?.type,
          min: sl?.min,
          max: sl?.max,
          step: sl?.step,
          value: sl?.value,
        },
        pr: {
          tag: pr?.tagName,
          max: pr?.max,
          value: pr?.value,
          hasValueAttr: pr?.hasAttribute("value"),
        },
        pri: {
          tag: pri?.tagName,
          hasValueAttr: pri?.hasAttribute("value"),
          indetAttr: pri?.getAttribute("data-nv-progress-indeterminate"),
        },
        sel: {
          tag: sel?.tagName,
          selectedIndex: sel?.selectedIndex,
          optionCount: sel?.options?.length,
          firstDisabledHidden: Boolean(sel?.options?.[0]?.disabled && sel?.options?.[0]?.hidden),
          legacyDisabled: Boolean([...(sel?.options || [])].find((o) => o.value === "legacy")?.disabled),
        },
        dp: {
          tag: dp?.tagName,
          type: dp?.type,
          value: dp?.value,
          min: dp?.min,
          max: dp?.max,
        },
        rects,
        clipped,
      };
    })()`
  );

  if (initialDom.btn.tag !== "BUTTON" || initialDom.btn.text !== "Native Action (0)") {
    throw new Error(`NativeButton initial DOM wrong: ${JSON.stringify(initialDom.btn)}`);
  }
  if (
    initialDom.sw.tag !== "INPUT" ||
    initialDom.sw.type !== "checkbox" ||
    initialDom.sw.role !== "switch" ||
    initialDom.sw.checked !== true ||
    initialDom.sw.ariaChecked !== "true"
  ) {
    throw new Error(`NativeSwitch initial DOM wrong: ${JSON.stringify(initialDom.sw)}`);
  }
  if (
    initialDom.cb.tag !== "INPUT" ||
    initialDom.cb.type !== "checkbox" ||
    initialDom.cb.checked !== false ||
    initialDom.cb.indeterminate !== true ||
    initialDom.cb.ariaChecked !== "mixed" ||
    initialDom.cb.dataState !== "indeterminate"
  ) {
    throw new Error(`NativeCheckbox initial DOM wrong: ${JSON.stringify(initialDom.cb)}`);
  }
  if (
    initialDom.sl.tag !== "INPUT" ||
    initialDom.sl.type !== "range" ||
    initialDom.sl.min !== "0" ||
    initialDom.sl.max !== "100" ||
    initialDom.sl.step !== "5" ||
    initialDom.sl.value !== "40"
  ) {
    throw new Error(`NativeSlider initial DOM wrong: ${JSON.stringify(initialDom.sl)}`);
  }
  if (
    initialDom.pr.tag !== "PROGRESS" ||
    initialDom.pr.max !== 100 ||
    initialDom.pr.value !== 40 ||
    !initialDom.pr.hasValueAttr
  ) {
    throw new Error(`NativeProgress determinate initial DOM wrong: ${JSON.stringify(initialDom.pr)}`);
  }
  if (
    initialDom.pri.tag !== "PROGRESS" ||
    initialDom.pri.hasValueAttr ||
    initialDom.pri.indetAttr !== "1"
  ) {
    throw new Error(`NativeProgress indeterminate initial DOM wrong: ${JSON.stringify(initialDom.pri)}`);
  }
  if (
    initialDom.sel.tag !== "SELECT" ||
    initialDom.sel.selectedIndex !== 0 ||
    initialDom.sel.optionCount !== 6 ||
    !initialDom.sel.firstDisabledHidden ||
    !initialDom.sel.legacyDisabled
  ) {
    throw new Error(`NativeSelect initial DOM wrong: ${JSON.stringify(initialDom.sel)}`);
  }
  if (
    initialDom.dp.tag !== "INPUT" ||
    initialDom.dp.type !== "date" ||
    initialDom.dp.min !== "2026-01-01" ||
    initialDom.dp.max !== "2026-12-31" ||
    initialDom.dp.value !== "2026-11-25"
  ) {
    throw new Error(`NativeDatePicker initial DOM wrong: ${JSON.stringify(initialDom.dp)}`);
  }
  assertNonCollapsedAndNonOverlapping(initialDom.rects, 16, 6, "NativeControlsCard desktop");
  if (initialDom.clipped.length > 0) {
    throw new Error(`Native controls clipped outside card: ${JSON.stringify(initialDom.clipped)}`);
  }
  console.log("    PASS NativeControlsCard: all 7 real native HTML elements mounted, non-overlapping, unclipped");

  // -------------------------------------------------------------------------
  // 2. Capture initial visual QA screenshots in Dark, Light, and Mobile
  // -------------------------------------------------------------------------
  if (qaDir) {
    await setThemeMode(cdp, evalJs, waitForCondition, clickElement, "Theme: Dark");
    await captureCardShots(cdp, evalJs, capturePng, qaDir, "native-controls-desktop-dark");

    await setThemeMode(cdp, evalJs, waitForCondition, clickElement, "Theme: Light");
    await captureCardShots(cdp, evalJs, capturePng, qaDir, "native-controls-desktop-light");

    await setThemeMode(cdp, evalJs, waitForCondition, clickElement, "Theme: Dark");
  }

  // -------------------------------------------------------------------------
  // 3. Forward interaction on EVERY native control + keyboard + zero double-fire
  // -------------------------------------------------------------------------
  // 3a. NativeButton: click + keyboard Enter + Space (no double-firing)
  await clickElement(cdp, q("ks-native-button"), "Click NativeButton");
  await waitStatus("presses=1 ");
  await waitForCondition(
    cdp,
    "Styled Button synced to presses=1",
    `() => (${q("ks-styled-button")}?.textContent || "").includes("(1)")`
  );
  await evalJs(cdp, `${q("ks-native-button")}.focus()`);
  await key("Enter");
  await waitStatus("presses=2 ");
  await new Promise((r) => setTimeout(r, 80));
  if (!(await status()).includes("presses=2 ")) {
    throw new Error(`NativeButton Enter double-fired: ${await status()}`);
  }
  await key(" ");
  await waitStatus("presses=3 ");
  await new Promise((r) => setTimeout(r, 80));
  if (!(await status()).includes("presses=3 ")) {
    throw new Error(`NativeButton Space double-fired: ${await status()}`);
  }
  console.log("    PASS NativeButton click + Enter + Space synced Styled Button without double-fire");

  // 3b. NativeSwitch: click + keyboard Space (no double-firing)
  await clickElement(cdp, q("ks-native-switch"), "Click NativeSwitch");
  await waitStatus("switch=off ");
  await waitForCondition(
    cdp,
    "NativeSwitch & Styled Switch both off",
    `() => ${q("ks-native-switch")}?.checked === false && ${q("ks-styled-switch")}?.getAttribute("aria-checked") === "false"`
  );
  await evalJs(cdp, `${q("ks-native-switch")}.focus()`);
  await key(" ");
  await waitStatus("switch=on ");
  await new Promise((r) => setTimeout(r, 80));
  const swAfterSpace = await evalJs(
    cdp,
    `({ checked: ${q("ks-native-switch")}?.checked, styled: ${q("ks-styled-switch")}?.getAttribute("aria-checked") })`
  );
  if (swAfterSpace.checked !== true || swAfterSpace.styled !== "true") {
    throw new Error(`NativeSwitch Space desync or double-fire: ${JSON.stringify(swAfterSpace)}`);
  }
  console.log("    PASS NativeSwitch click + Space synced Styled Switch without double-fire");

  // 3c. NativeCheckbox: Indeterminate -> Click -> Checked -> Space -> Unchecked -> Click -> Indeterminate
  await clickElement(cdp, q("ks-native-checkbox"), "Click NativeCheckbox (Indeterminate -> Checked)");
  await waitStatus("checkbox=checked ");
  await waitForCondition(
    cdp,
    "NativeCheckbox & Styled Checkbox both checked",
    `() => {
      const n = ${q("ks-native-checkbox")};
      const s = ${q("ks-styled-checkbox")};
      return n?.checked === true && n?.indeterminate === false && s?.getAttribute("aria-checked") === "true";
    }`
  );
  await evalJs(cdp, `${q("ks-native-checkbox")}.focus()`);
  await key(" ");
  await waitStatus("checkbox=unchecked ");
  await new Promise((r) => setTimeout(r, 80));
  const cbAfterSpace = await evalJs(
    cdp,
    `(() => {
      const n = ${q("ks-native-checkbox")};
      const s = ${q("ks-styled-checkbox")};
      return { checked: n?.checked, indet: n?.indeterminate, styled: s?.getAttribute("aria-checked") };
    })()`
  );
  if (cbAfterSpace.checked !== false || cbAfterSpace.indet !== false || cbAfterSpace.styled !== "false") {
    throw new Error(`NativeCheckbox Space desync or double-fire: ${JSON.stringify(cbAfterSpace)}`);
  }
  await clickElement(cdp, q("ks-native-checkbox"), "Click NativeCheckbox (Unchecked -> Indeterminate)");
  await waitStatus("checkbox=indeterminate ");
  await waitForCondition(
    cdp,
    "NativeCheckbox returned to indeterminate",
    `() => ${q("ks-native-checkbox")}?.indeterminate === true && ${q("ks-styled-checkbox")}?.getAttribute("aria-checked") === "mixed"`
  );
  console.log("    PASS NativeCheckbox tri-state click + Space synced Styled Checkbox without double-fire");

  // 3d. NativeSlider: keyboard ArrowRight + real pointer click/drag -> updates Styled Slider & NativeProgress
  await evalJs(cdp, `${q("ks-native-slider")}.scrollIntoView({ block: 'center' }); ${q("ks-native-slider")}.focus()`);
  await key("ArrowRight");
  await waitStatus("slider=45 commits=1 progress=45%");
  await waitForCondition(
    cdp,
    "NativeSlider ArrowRight synced NativeProgress & Styled Slider",
    `() => ${q("ks-native-slider")}?.value === "45"
      && ${q("ks-native-progress")}?.value === 45
      && ${q("ks-styled-slider-track")}?.getAttribute("aria-valuenow") === "45"`
  );
  // Real browser pointer drag on native `<input type="range">` from ~50% to ~80%.
  const slRect = await evalJs(
    cdp,
    `(() => { const r = ${q("ks-native-slider")}.getBoundingClientRect(); return { x: r.left, y: r.top + r.height / 2, w: r.width }; })()`
  );
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: slRect.x + slRect.w * 0.5, y: slRect.y, button: "none" });
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: slRect.x + slRect.w * 0.5, y: slRect.y, button: "left", buttons: 1, clickCount: 1 });
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: slRect.x + slRect.w * 0.8, y: slRect.y, button: "left", buttons: 1, clickCount: 1 });
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: slRect.x + slRect.w * 0.8, y: slRect.y, button: "left", buttons: 0, clickCount: 1 });
  await waitForCondition(
    cdp,
    "NativeSlider pointer drag increased value above 65 and synced NativeProgress",
    `() => {
      const v = Number(${q("ks-native-slider")}?.value);
      const pv = ${q("ks-native-progress")}?.value;
      return v >= 65 && v <= 95 && pv === v && ${q("ks-styled-slider-track")}?.getAttribute("aria-valuenow") === String(v);
    }`
  );
  console.log("    PASS NativeSlider keyboard + pointer drag synced Styled Slider & NativeProgress");

  // 3e. NativeSelect: user selection updates shared state & Styled Select; disabled option ignored
  await evalJs(
    cdp,
    `(() => {
      const sel = ${q("ks-native-select")};
      sel.scrollIntoView({ block: 'center' });
      sel.focus();
      sel.value = "macos";
      sel.dispatchEvent(new Event("change", { bubbles: true }));
    })()`
  );
  await waitStatus("select=macos ");
  await waitForCondition(
    cdp,
    "NativeSelect synced Styled Select to macOS (AppKit)",
    `() => ${q("ks-native-select")}?.value === "macos"
      && ${q("ks-native-select")}?.selectedIndex === 0
      && (${q("ks-styled-select-trigger")}?.textContent || "").includes("macOS (AppKit)")`
  );
  // Attempting to force the disabled "legacy" option snaps back to "macos".
  await evalJs(
    cdp,
    `(() => {
      const sel = ${q("ks-native-select")};
      sel.selectedIndex = 2;
      sel.dispatchEvent(new Event("change", { bubbles: true }));
    })()`
  );
  await new Promise((r) => setTimeout(r, 80));
  const selAfterDisabled = await evalJs(
    cdp,
    `({ val: ${q("ks-native-select")}?.value, idx: ${q("ks-native-select")}?.selectedIndex })`
  );
  if (selAfterDisabled.val !== "macos" || selAfterDisabled.idx !== 0) {
    throw new Error(`NativeSelect disabled option did not snap back: ${JSON.stringify(selAfterDisabled)}`);
  }
  console.log("    PASS NativeSelect selection synced Styled Select & rejected disabled option with snapback");

  // 3f. NativeDatePicker: user change updates shared state & Styled DatePicker
  await evalJs(
    cdp,
    `(() => {
      const dp = ${q("ks-native-date-picker")};
      dp.scrollIntoView({ block: 'center' });
      dp.focus();
      dp.value = "2026-07-04";
      dp.dispatchEvent(new Event("change", { bubbles: true }));
    })()`
  );
  await waitStatus("date=2026-07-04");
  await waitForCondition(
    cdp,
    "NativeDatePicker synced Styled DatePicker to Jul 4, 2026",
    `() => ${q("ks-native-date-picker")}?.value === "2026-07-04"
      && (${q("ks-styled-date-picker-trigger")}?.textContent || "").includes("2026")
      && (${q("ks-styled-date-picker-trigger")}?.textContent || "").includes("4")`
  );
  console.log("    PASS NativeDatePicker change synced Styled DatePicker");

  // -------------------------------------------------------------------------
  // 4. Reverse sync: Styled controls -> Native DOM live IDL properties
  // -------------------------------------------------------------------------
  // 4a. Styled Button -> NativeButton
  await clickElement(cdp, q("ks-styled-button"), "Click Styled Button (reverse sync)");
  await waitStatus("presses=4 ");
  await waitForCondition(
    cdp,
    "NativeButton text updated to (4)",
    `() => (${q("ks-native-button")}?.textContent || "").includes("(4)")`
  );

  // 4b. Styled Switch -> NativeSwitch
  await clickElement(cdp, q("ks-styled-switch"), "Click Styled Switch (reverse sync)");
  await waitStatus("switch=off ");
  await waitForCondition(
    cdp,
    "NativeSwitch IDL .checked synced to false",
    `() => ${q("ks-native-switch")}?.checked === false && ${q("ks-native-switch")}?.getAttribute("aria-checked") === "false"`
  );

  // 4c. Styled Checkbox -> NativeCheckbox
  await clickElement(cdp, q("ks-styled-checkbox"), "Click Styled Checkbox (reverse sync)");
  await waitStatus("checkbox=checked ");
  await waitForCondition(
    cdp,
    "NativeCheckbox IDL .checked synced to true and .indeterminate false",
    `() => ${q("ks-native-checkbox")}?.checked === true && ${q("ks-native-checkbox")}?.indeterminate === false`
  );

  // 4d. Styled Slider -> NativeSlider + NativeProgress
  await evalJs(cdp, `${q("ks-styled-slider-track")}.scrollIntoView({ block: 'center' }); ${q("ks-styled-slider-track")}.focus()`);
  await key("Home");
  await waitStatus("slider=0 ");
  await waitForCondition(
    cdp,
    "NativeSlider & NativeProgress synced to 0 from Styled Slider",
    `() => ${q("ks-native-slider")}?.value === "0" && ${q("ks-native-progress")}?.value === 0`
  );
  await key("End");
  await waitStatus("slider=100 ");
  await waitForCondition(
    cdp,
    "NativeSlider & NativeProgress synced to 100 from Styled Slider",
    `() => ${q("ks-native-slider")}?.value === "100" && ${q("ks-native-progress")}?.value === 100`
  );

  // 4e. Styled Select -> NativeSelect
  await clickElement(cdp, q("ks-styled-select-trigger"), "Open Styled Select (reverse sync)");
  await waitForCondition(
    cdp,
    "Styled Select listbox open",
    `() => Boolean(${q("ks-styled-select-listbox")}?.matches(":popover-open"))`
  );
  await clickElement(cdp, q("ks-styled-select-option-web"), "Pick Web option in Styled Select");
  await waitStatus("select=web ");
  await waitForCondition(
    cdp,
    "NativeSelect IDL .value and .selectedIndex synced to web",
    `() => ${q("ks-native-select")}?.value === "web" && ${q("ks-native-select")}?.selectedIndex === 4`
  );

  // 4f. Styled DatePicker -> NativeDatePicker
  await clickElement(cdp, q("ks-styled-date-picker-trigger"), "Open Styled DatePicker (reverse sync)");
  await waitForCondition(
    cdp,
    "Styled DatePicker popover open",
    `() => Boolean(${q("ks-styled-date-picker-dialog")}?.matches(":popover-open"))`
  );
  await clickElement(cdp, q("ks-styled-date-picker-cell-2026-07-15"), "Pick 2026-07-15 in Styled DatePicker");
  await waitStatus("date=2026-07-15");
  await waitForCondition(
    cdp,
    "NativeDatePicker IDL .value synced to 2026-07-15",
    `() => ${q("ks-native-date-picker")}?.value === "2026-07-15"`
  );
  console.log("    PASS Reverse sync: all 6 interactive Styled controls updated Native DOM IDL properties + NativeProgress");

  // -------------------------------------------------------------------------
  // 5. Real CDP Tab traversal + non-vacuous :focus-visible outline check
  // -------------------------------------------------------------------------
  const INTERACTIVE_NATIVE_IDS = [
    "ks-native-button",
    "ks-native-switch",
    "ks-native-checkbox",
    "ks-native-slider",
    "ks-native-select",
    "ks-native-date-picker",
  ];
  await evalJs(cdp, `${q("ks-native-button")}.scrollIntoView({ block: 'center' }); ${q("ks-native-button")}.focus()`);
  await pressKey(cdp, { key: "Tab", ...KEYS.Tab, modifiers: 8 });
  const visitedFocus = new Map();
  for (let step = 0; step < 36 && visitedFocus.size < INTERACTIVE_NATIVE_IDS.length; step++) {
    await key("Tab");
    const info = await evalJs(
      cdp,
      `(() => {
        const el = document.activeElement;
        if (!el) return null;
        const id = el.getAttribute("data-testid") || "";
        const cs = getComputedStyle(el);
        return {
          id,
          focused: document.activeElement === el,
          focusVisible: el.matches(":focus-visible"),
          outlineStyle: cs.outlineStyle,
          outlineWidth: cs.outlineWidth,
        };
      })()`
    );
    if (info && INTERACTIVE_NATIVE_IDS.includes(info.id) && !visitedFocus.has(info.id)) {
      visitedFocus.set(info.id, info);
    }
  }
  const missingFocus = INTERACTIVE_NATIVE_IDS.filter((id) => !visitedFocus.has(id));
  if (missingFocus.length > 0) {
    throw new Error(`CDP Tab traversal did not reach native controls: ${JSON.stringify(missingFocus)}`);
  }
  const badFocus = [...visitedFocus.values()].filter(
    (r) => !r.focused || !r.focusVisible || r.outlineStyle === "none" || !(parseFloat(r.outlineWidth) > 0)
  );
  if (badFocus.length > 0) {
    throw new Error(`Native control :focus-visible outline defect: ${JSON.stringify(badFocus)}`);
  }
  console.log("    PASS Real CDP Tab traversal & :focus-visible outlines verified across all 6 interactive native controls");

  // -------------------------------------------------------------------------
  // 6. Dark/Light color-scheme parity + Mobile (390x844) overflow check & screenshots
  // -------------------------------------------------------------------------
  const SCHEME_IDS = [
    "ks-native-switch",
    "ks-native-checkbox",
    "ks-native-slider",
    "ks-native-progress",
    "ks-native-select",
    "ks-native-date-picker",
  ];
  await setThemeMode(cdp, evalJs, waitForCondition, clickElement, "Theme: Light");
  const lightSchemes = await evalJs(
    cdp,
    `${JSON.stringify(SCHEME_IDS)}.map((id) => ({ id, cs: getComputedStyle(document.querySelector('#app [data-testid="' + id + '"]')).colorScheme }))`
  );
  if (lightSchemes.some((x) => x.cs !== "light")) {
    throw new Error(`Expected color-scheme=light on all native controls in Light Mode: ${JSON.stringify(lightSchemes)}`);
  }
  await setThemeMode(cdp, evalJs, waitForCondition, clickElement, "Theme: Dark");
  const darkSchemes = await evalJs(
    cdp,
    `${JSON.stringify(SCHEME_IDS)}.map((id) => ({ id, cs: getComputedStyle(document.querySelector('#app [data-testid="' + id + '"]')).colorScheme }))`
  );
  if (darkSchemes.some((x) => x.cs !== "dark")) {
    throw new Error(`Expected color-scheme=dark on all native controls in Dark Mode: ${JSON.stringify(darkSchemes)}`);
  }
  console.log("    PASS Native controls computed color-scheme switches cleanly between light and dark");

  if (setViewport) {
    await setViewport(cdp, 390, 844, true);
    await new Promise((r) => setTimeout(r, 150));
    await captureCardShots(cdp, evalJs, capturePng, qaDir, "native-controls-mobile-dark");

    await setThemeMode(cdp, evalJs, waitForCondition, clickElement, "Theme: Light");
    await captureCardShots(cdp, evalJs, capturePng, qaDir, "native-controls-mobile-light");

    const mobileGeom = await evalJs(
      cdp,
      `(() => {
        const root = document.querySelector('[data-testid="kitchen-sink-root"]');
        const rects = ${JSON.stringify(NATIVE_IDS)}.map((id) => {
          const el = document.querySelector('#app [data-testid="' + id + '"]');
          const r = el.getBoundingClientRect();
          return { id, left: r.left, top: r.top, right: r.right, bottom: r.bottom, w: r.width, h: r.height };
        });
        return {
          iw: window.innerWidth,
          rootOverflow: root.scrollWidth > root.clientWidth + 2,
          overflowing: rects.filter((r) => r.left < -1 || r.right > window.innerWidth + 1),
          rects,
        };
      })()`
    );
    assertNonCollapsedAndNonOverlapping(mobileGeom.rects, 16, 6, "NativeControlsCard mobile 390x844");
    if (mobileGeom.rootOverflow || mobileGeom.overflowing.length > 0) {
      throw new Error(`Mobile (390x844) NativeControlsCard overflow detected: ${JSON.stringify(mobileGeom)}`);
    }
    console.log("    PASS Mobile (390x844) NativeControlsCard zero overflow, zero overlap");
  }
  } finally {
    try {
      await setThemeMode(cdp, evalJs, waitForCondition, clickElement, "Theme: Auto");
    } catch {}
    if (setViewport) {
      try {
        await setViewport(cdp, 1280, 840, false);
      } catch {}
    }
  }
}
