/**
 * Helper checks for Rows 8–9 (`NativeSegmentedControl`, `NativeColorPicker`),
 * CDP Tab traversal, color-scheme parity, and Mobile (390x844) geometry QA.
 */

import { assertNonCollapsedAndNonOverlapping } from "../helpers.mjs";

export const NATIVE_IDS = [
  "ks-native-button",
  "ks-native-switch",
  "ks-native-checkbox",
  "ks-native-slider",
  "ks-native-progress",
  "ks-native-progress-indeterminate",
  "ks-native-select",
  "ks-native-date-picker",
  "ks-native-segmented",
  "ks-native-color-picker",
  "ks-native-time-picker",
  "ks-native-stepper",
];

export async function verifySegmentedAndColorInitialDom(cdp, evalJs, q) {
  const dom = await evalJs(
    cdp,
    `(() => {
      const seg = ${q("ks-native-segmented")};
      const segBtns = seg ? [...seg.querySelectorAll('button[role="radio"]')].map((b) => ({
        idx: b.getAttribute("data-nv-seg-idx"),
        text: b.textContent?.trim(),
        ariaChecked: b.getAttribute("aria-checked"),
        tabIndexAttr: b.getAttribute("tabindex"),
        disabled: b.disabled,
      })) : [];
      const cp = ${q("ks-native-color-picker")};
      const cpRect = cp ? cp.getBoundingClientRect() : null;
      return {
        seg: {
          tag: seg?.tagName,
          role: seg?.getAttribute("role"),
          hasDataAttr: Boolean(seg?.hasAttribute("data-nv-segmented-control")),
          hasOuterTabindex: Boolean(seg?.hasAttribute("tabindex")),
          buttons: segBtns,
        },
        cp: {
          tag: cp?.tagName,
          type: cp?.type,
          value: cp?.value,
          w: cpRect?.width || 0,
          h: cpRect?.height || 0,
        },
      };
    })()`
  );

  if (
    dom.seg.tag !== "DIV" ||
    dom.seg.role !== "radiogroup" ||
    !dom.seg.hasDataAttr ||
    dom.seg.hasOuterTabindex ||
    dom.seg.buttons.length !== 4 ||
    dom.seg.buttons[0].ariaChecked !== "true" ||
    dom.seg.buttons[0].tabIndexAttr !== "0" ||
    dom.seg.buttons[1].tabIndexAttr !== "-1" ||
    dom.seg.buttons[3].disabled !== true
  ) {
    throw new Error(`NativeSegmentedControl initial DOM wrong: ${JSON.stringify(dom.seg)}`);
  }
  if (
    dom.cp.tag !== "INPUT" ||
    dom.cp.type !== "color" ||
    dom.cp.value !== "#294dc2" ||
    !(dom.cp.w > 0 && dom.cp.h > 0)
  ) {
    throw new Error(`NativeColorPicker initial DOM wrong: ${JSON.stringify(dom.cp)}`);
  }
}

export async function verifySegmentedAndColorForwardAndReverse({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  key,
  q,
  waitStatus,
}) {
  // 3g. NativeSegmentedControl: pointer click -> Week, ArrowRight -> Month, ArrowRight -> skips disabled Year -> Day, ArrowLeft -> Month
  await clickElement(
    cdp,
    `${q("ks-native-segmented")}.querySelector('button[data-nv-seg-idx="1"]')`,
    "Click NativeSegmentedControl Week segment"
  );
  await waitStatus("segment=week ");
  await waitForCondition(
    cdp,
    "NativeSegmentedControl & Styled segments synced to Week",
    `() => ${q("ks-native-segmented")}?.querySelector('button[data-nv-seg-idx="1"]')?.getAttribute("aria-checked") === "true"
      && ${q("ks-native-segmented")}?.querySelector('button[data-nv-seg-idx="1"]')?.getAttribute("tabindex") === "0"
      && ${q("ks-styled-segmented-week")}?.getAttribute("aria-checked") === "true"`
  );

  await evalJs(
    cdp,
    `${q("ks-native-segmented")}.querySelector('button[data-nv-seg-idx="1"]').focus()`
  );
  await key("ArrowRight");
  await waitStatus("segment=month ");
  await waitForCondition(
    cdp,
    "NativeSegmentedControl ArrowRight moved focus & selection to Month (idx 2)",
    `() => document.activeElement?.getAttribute("data-nv-seg-idx") === "2"
      && ${q("ks-native-segmented")}?.querySelector('button[data-nv-seg-idx="2"]')?.getAttribute("aria-checked") === "true"
      && ${q("ks-styled-segmented-month")}?.getAttribute("aria-checked") === "true"`
  );

  await key("ArrowRight");
  await waitStatus("segment=day ");
  await waitForCondition(
    cdp,
    "NativeSegmentedControl ArrowRight skipped disabled Year (idx 3) and wrapped to Day (idx 0)",
    `() => document.activeElement?.getAttribute("data-nv-seg-idx") === "0"
      && ${q("ks-native-segmented")}?.querySelector('button[data-nv-seg-idx="0"]')?.getAttribute("aria-checked") === "true"`
  );

  await key("ArrowLeft");
  await waitStatus("segment=month ");
  await waitForCondition(
    cdp,
    "NativeSegmentedControl ArrowLeft skipped disabled Year (idx 3) and wrapped to Month (idx 2)",
    `() => document.activeElement?.getAttribute("data-nv-seg-idx") === "2"
      && ${q("ks-native-segmented")}?.querySelector('button[data-nv-seg-idx="2"]')?.getAttribute("aria-checked") === "true"`
  );

  // Clicking disabled 4th segment ("Year (disabled)") must be rejected without changing selection.
  await clickElement(
    cdp,
    `${q("ks-native-segmented")}.querySelector('button[data-nv-seg-idx="3"]')`,
    "Click disabled NativeSegmentedControl Year segment"
  );
  await evalJs(cdp, `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
  const segAfterDisabled = await evalJs(
    cdp,
    `({
      status: ${q("ks-native-controls-status")}?.textContent || "",
      monthChecked: ${q("ks-native-segmented")}?.querySelector('button[data-nv-seg-idx="2"]')?.getAttribute("aria-checked"),
      yearChecked: ${q("ks-native-segmented")}?.querySelector('button[data-nv-seg-idx="3"]')?.getAttribute("aria-checked"),
    })`
  );
  if (
    !segAfterDisabled.status.includes("segment=month ") ||
    segAfterDisabled.monthChecked !== "true" ||
    segAfterDisabled.yearChecked !== "false"
  ) {
    throw new Error(`NativeSegmentedControl disabled segment click mutated state: ${JSON.stringify(segAfterDisabled)}`);
  }
  console.log("    PASS NativeSegmentedControl click + ArrowRight/ArrowLeft + disabled rejection synced Styled");

  // 3h. NativeColorPicker: live input + change events sync styled swatch & hex readout
  await evalJs(
    cdp,
    `(() => {
      const cp = ${q("ks-native-color-picker")};
      cp.scrollIntoView({ block: 'center' });
      cp.focus();
      cp.value = "#7c3aed";
      cp.dispatchEvent(new Event("input", { bubbles: true }));
    })()`
  );
  await waitStatus("color=#7c3aed color_commits=0");
  await waitForCondition(
    cdp,
    "NativeColorPicker input synced styled hex readout to #7c3aed",
    `() => (${q("ks-styled-color-hex")}?.textContent || "").trim() === "#7c3aed"`
  );

  await evalJs(
    cdp,
    `(() => {
      const cp = ${q("ks-native-color-picker")};
      cp.value = "#e11d48";
      cp.dispatchEvent(new Event("change", { bubbles: true }));
    })()`
  );
  await waitStatus("color=#e11d48 color_commits=1");
  await waitForCondition(
    cdp,
    "NativeColorPicker change synced styled hex readout & input.value to #e11d48",
    `() => ${q("ks-native-color-picker")}?.value === "#e11d48"
      && (${q("ks-styled-color-hex")}?.textContent || "").trim() === "#e11d48"`
  );
  console.log("    PASS NativeColorPicker input + change synced Styled swatch & hex readout");

  // 4g. Reverse sync: Styled Segmented Button -> NativeSegmentedControl
  await clickElement(cdp, q("ks-styled-segmented-week"), "Click Styled Segmented Week (reverse sync)");
  await waitStatus("segment=week ");
  await waitForCondition(
    cdp,
    "NativeSegmentedControl aria-checked & tabindex synced to Week (idx 1)",
    `() => ${q("ks-native-segmented")}?.querySelector('button[data-nv-seg-idx="1"]')?.getAttribute("aria-checked") === "true"
      && ${q("ks-native-segmented")}?.querySelector('button[data-nv-seg-idx="1"]')?.getAttribute("tabindex") === "0"`
  );

  // 4h. Reverse sync: Styled Preset Swatch -> NativeColorPicker
  await clickElement(cdp, q("ks-styled-color-preset-emerald"), "Click Styled Emerald swatch (reverse sync)");
  await waitStatus("color=#006e35 ");
  await waitForCondition(
    cdp,
    "NativeColorPicker IDL .value synced to #006e35",
    `() => ${q("ks-native-color-picker")}?.value === "#006e35"
      && (${q("ks-native-color-hex")}?.textContent || "").trim() === "#006e35"`
  );
  console.log("    PASS Reverse sync: Styled Segmented + Color Swatch updated Native DOM IDL properties");
}

export async function verifyTabFocusSchemeAndMobile({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  pressKey,
  key,
  KEYS,
  q,
  setThemeMode,
  setViewport,
  captureCardShots,
  capturePng,
  qaDir,
}) {
  // 5. Real CDP Tab traversal + non-vacuous :focus-visible outline check (all 10 interactive controls)
  const INTERACTIVE_NATIVE_IDS = [
    "ks-native-button",
    "ks-native-switch",
    "ks-native-checkbox",
    "ks-native-slider",
    "ks-native-select",
    "ks-native-date-picker",
    "ks-native-segmented",
    "ks-native-color-picker",
    "ks-native-time-picker",
    "ks-native-stepper",
  ];
  await evalJs(cdp, `${q("ks-native-button")}.scrollIntoView({ block: 'center' }); ${q("ks-native-button")}.focus()`);
  await pressKey(cdp, { key: "Tab", ...KEYS.Tab, modifiers: 8 });
  const visitedFocus = new Map();
  let segOuterFocused = false;
  let segTabStops = 0;
  let stepperOuterFocused = false;

  for (let step = 0; step < 120 && visitedFocus.size < INTERACTIVE_NATIVE_IDS.length; step++) {
    await key("Tab");
    const info = await evalJs(
      cdp,
      `(() => {
        const el = document.activeElement;
        if (!el) return null;
        const directId = el.getAttribute("data-testid") || "";
        const segGroup = el.closest('[data-testid="ks-native-segmented"]');
        const isSegRadio = Boolean(segGroup && el.matches('button[role="radio"]'));
        const stepperGroup = el.closest('[data-testid="ks-native-stepper"]');
        const isStepperBtn = Boolean(stepperGroup && el.matches('button[data-nv-stepper-op]'));
        const id = isSegRadio ? "ks-native-segmented" : (isStepperBtn ? "ks-native-stepper" : directId);
        const cs = getComputedStyle(el);
        return {
          id,
          isSegOuter: directId === "ks-native-segmented",
          isSegRadio,
          isStepperOuter: directId === "ks-native-stepper",
          focused: document.activeElement === el,
          focusVisible: el.matches(":focus-visible"),
          outlineStyle: cs.outlineStyle,
          outlineWidth: cs.outlineWidth,
        };
      })()`
    );
    if (!info) continue;
    if (info.isSegOuter) segOuterFocused = true;
    if (info.isSegRadio) segTabStops += 1;
    if (info.isStepperOuter) stepperOuterFocused = true;
    if (INTERACTIVE_NATIVE_IDS.includes(info.id) && !visitedFocus.has(info.id)) {
      visitedFocus.set(info.id, info);
    }
  }
  if (segOuterFocused) {
    throw new Error("NativeSegmentedControl outer radiogroup div received Tab focus (must be single radio tab stop)");
  }
  if (segTabStops !== 1) {
    throw new Error(`NativeSegmentedControl expected exactly 1 Tab stop inside radiogroup, got ${segTabStops}`);
  }
  if (stepperOuterFocused) {
    throw new Error("NativeStepper outer group div received Tab focus (must focus inner dec/inc buttons)");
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
  console.log("    PASS Real CDP Tab traversal & :focus-visible outlines verified across all 10 interactive native controls");

  // 6. Dark/Light color-scheme parity + Mobile (390x844) overflow check & screenshots
  const SCHEME_IDS = [
    "ks-native-switch",
    "ks-native-checkbox",
    "ks-native-slider",
    "ks-native-progress",
    "ks-native-select",
    "ks-native-date-picker",
    "ks-native-segmented",
    "ks-native-color-picker",
    "ks-native-time-picker",
    "ks-native-stepper",
  ];
  const readContrastJs = `(() => {
    const schemes = ${JSON.stringify(SCHEME_IDS)}.map((id) => ({
      id,
      cs: getComputedStyle(document.querySelector('#app [data-testid="' + id + '"]')).colorScheme,
    }));
    const seg = ${q("ks-native-segmented")};
    const pill = seg?.querySelector('button[aria-checked="true"]');
    const toLuma = (css) => {
      const c = document.createElement("canvas");
      c.width = 1;
      c.height = 1;
      const ctx = c.getContext("2d");
      ctx.fillStyle = css || "transparent";
      ctx.fillRect(0, 0, 1, 1);
      const [r, g, b, a] = ctx.getImageData(0, 0, 1, 1).data;
      return a === 0 ? -1 : (0.299 * r + 0.587 * g + 0.114 * b);
    };
    const trackBg = getComputedStyle(seg).backgroundColor;
    const pillBg = getComputedStyle(pill).backgroundColor;
    return { schemes, trackBg, pillBg, trackLuma: toLuma(trackBg), pillLuma: toLuma(pillBg) };
  })()`;

  await setThemeMode(cdp, evalJs, waitForCondition, clickElement, "Theme: Light");
  await waitForCondition(
    cdp,
    "Light Mode color-scheme & active segment pill brighter than track",
    `() => { const r = ${readContrastJs}; return r.schemes.every((x) => x.cs === "light") && r.trackLuma >= 0 && r.pillLuma > r.trackLuma + 5; }`
  );
  await setThemeMode(cdp, evalJs, waitForCondition, clickElement, "Theme: Dark");
  await waitForCondition(
    cdp,
    "Dark Mode color-scheme & active segment pill brighter than track",
    `() => { const r = ${readContrastJs}; return r.schemes.every((x) => x.cs === "dark") && r.trackLuma >= 0 && r.pillLuma > r.trackLuma + 5; }`
  );
  console.log("    PASS Native controls color-scheme & active-pill vs track contrast verified in Light and Dark modes");

  if (setViewport) {
    await setViewport(cdp, 390, 844, true);
    await waitForCondition(cdp, "Mobile viewport width settled to 390", `() => window.innerWidth === 390`);
    await evalJs(cdp, `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
    await captureCardShots(cdp, evalJs, capturePng, qaDir, "native-controls-mobile-dark");

    await setThemeMode(cdp, evalJs, waitForCondition, clickElement, "Theme: Light");
    await evalJs(cdp, `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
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
        const styledRects = [
          "ks-styled-segmented",
          "ks-styled-color-picker",
          "ks-styled-time-controls",
          "ks-styled-stepper-controls",
        ].map((id) => {
          const el = document.querySelector('#app [data-testid="' + id + '"]');
          const r = el.getBoundingClientRect();
          return { id, left: r.left, top: r.top, right: r.right, bottom: r.bottom, w: r.width, h: r.height };
        });
        return {
          iw: window.innerWidth,
          rootOverflow: root.scrollWidth > root.clientWidth + 2,
          overflowing: [...rects, ...styledRects].filter((r) => r.left < -1 || r.right > window.innerWidth + 1),
          styledSegHeight: styledRects[0]?.h || 0,
          rects,
        };
      })()`
    );
    assertNonCollapsedAndNonOverlapping(mobileGeom.rects, 16, 6, "NativeControlsCard mobile 390x844");
    if (mobileGeom.rootOverflow || mobileGeom.overflowing.length > 0 || mobileGeom.styledSegHeight > 44) {
      throw new Error(`Mobile (390x844) NativeControlsCard overflow or wrapping defect: ${JSON.stringify(mobileGeom)}`);
    }
    console.log("    PASS Mobile (390x844) NativeControlsCard zero overflow, zero overlap, compact styled segments");
  }
}
