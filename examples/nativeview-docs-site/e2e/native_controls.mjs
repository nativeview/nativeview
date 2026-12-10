// Live Chrome CDP E2E & visual QA for `/docs/guides/native-controls/` (all 11 OS-native controls).
// Imported by `run.mjs`.

import { realClick } from "./pass2.mjs";

function emulateScheme(cdp, scheme) {
  return cdp.send("Emulation.setEmulatedMedia", {
    features: [
      { name: "prefers-color-scheme", value: scheme },
      { name: "prefers-contrast", value: "no-preference" },
    ],
  });
}

async function waitHydrated(cdp, label) {
  await cdp.waitFor(`!!window.__NV_DOCS__ || !!window.__NV_DOCS_ERROR__`, 12000, `${label} hydration`);
  const err = await cdp.eval(`window.__NV_DOCS_ERROR__ || null`);
  if (err) throw new Error(`${label}: hydration error: ${err}`);
}

export async function runNativeControlsScenarios({
  createPageCdp,
  debugPort,
  origin,
  shotsDir,
  path,
  assert,
}) {
  console.log("==> Native Controls: all 11 semantic elements, live interactions, Light/Dark & Mobile QA");
  const { cdp } = await createPageCdp(debugPort);
  await cdp.setViewport(1440, 900, false, 1);
  await emulateScheme(cdp, "dark");

  await cdp.navigate(`${origin}/docs/guides/native-controls/`);
  await waitHydrated(cdp, "/docs/guides/native-controls desktop dark");
  await cdp.waitFor(
    `document.querySelector('[data-nv-island="native-controls"]')?.getAttribute("data-nv-hydrated") === "true"`,
    5000,
    "native-controls island hydrated on load"
  );

  const hydInfo = await cdp.eval(`({
    mismatches: window.__NV_DOCS__.mismatches,
    replaced: window.__NV_DOCS__.replaced_nodes,
    adopted: window.__NV_DOCS__.adopted_nodes,
    dark: window.__NV_DOCS__.dark_mode,
    docOverflow: document.documentElement.scrollWidth - window.innerWidth,
  })`);
  assert(hydInfo.mismatches === 0, `native-controls mismatches=${hydInfo.mismatches}`);
  assert(hydInfo.replaced === 0, `native-controls replaced=${hydInfo.replaced}`);
  assert(hydInfo.adopted > 50, `native-controls adopted=${hydInfo.adopted}`);
  assert(hydInfo.dark === true, `native-controls expected dark_mode=true`);
  assert(hydInfo.docOverflow <= 0, `native-controls desktop dark docOverflow=${hydInfo.docOverflow}`);

  // Verify all 11 native controls render with real semantic HTML elements & non-zero bounding boxes.
  const elements = await cdp.eval(`(() => {
    const box = (el) => {
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { w: Math.round(r.width), h: Math.round(r.height) };
    };
    const byId = (id) => document.querySelector('[data-testid="' + id + '"]');
    const btn = byId("pg-nc-button");
    const sw = byId("pg-nc-switch");
    const cb = byId("pg-nc-checkbox");
    const sl = byId("pg-nc-slider");
    const pr = byId("pg-nc-progress");
    const pri = byId("pg-nc-progress-indeterminate");
    const st = byId("pg-nc-stepper");
    const sel = byId("pg-nc-select");
    const seg = byId("pg-nc-segmented");
    const dt = byId("pg-nc-date");
    const tm = byId("pg-nc-time");
    const cl = byId("pg-nc-color");
    return {
      button: btn && { tag: btn.tagName, box: box(btn) },
      switch: sw && { tag: sw.tagName, type: sw.type, role: sw.getAttribute("role"), box: box(sw) },
      checkbox: cb && { tag: cb.tagName, type: cb.type, indet: cb.indeterminate, box: box(cb) },
      slider: sl && { tag: sl.tagName, type: sl.type, val: sl.value, box: box(sl) },
      progress: pr && { tag: pr.tagName, val: pr.value, max: pr.max, box: box(pr) },
      progressIndet: pri && { tag: pri.tagName, hasVal: pri.hasAttribute("value"), box: box(pri) },
      stepper: st && { tag: st.tagName, role: st.getAttribute("role"), buttons: st.querySelectorAll("button").length, box: box(st) },
      select: sel && { tag: sel.tagName, options: sel.querySelectorAll("option").length, box: box(sel) },
      segmented: seg && { role: seg.getAttribute("role"), radios: seg.querySelectorAll('[role="radio"]').length, box: box(seg) },
      date: dt && { tag: dt.tagName, type: dt.type, val: dt.value, box: box(dt) },
      time: tm && { tag: tm.tagName, type: tm.type, val: tm.value, box: box(tm) },
      color: cl && { tag: cl.tagName, type: cl.type, val: cl.value, box: box(cl) },
    };
  })()`);

  assert(elements.button?.tag === "BUTTON" && elements.button.box.w > 0 && elements.button.box.h > 0, `NativeButton: ${JSON.stringify(elements.button)}`);
  assert(elements.switch?.tag === "INPUT" && elements.switch.type === "checkbox" && elements.switch.role === "switch" && elements.switch.box.w > 0 && elements.switch.box.h > 0, `NativeSwitch: ${JSON.stringify(elements.switch)}`);
  assert(elements.checkbox?.tag === "INPUT" && elements.checkbox.type === "checkbox" && elements.checkbox.indet === true && elements.checkbox.box.w > 0 && elements.checkbox.box.h > 0, `NativeCheckbox: ${JSON.stringify(elements.checkbox)}`);
  assert(elements.slider?.tag === "INPUT" && elements.slider.type === "range" && elements.slider.val === "60" && elements.slider.box.w > 0 && elements.slider.box.h > 0, `NativeSlider: ${JSON.stringify(elements.slider)}`);
  assert(elements.progress?.tag === "PROGRESS" && elements.progress.val === 60 && elements.progress.max === 100 && elements.progress.box.w > 0 && elements.progress.box.h > 0, `NativeProgress: ${JSON.stringify(elements.progress)}`);
  assert(elements.progressIndet?.tag === "PROGRESS" && elements.progressIndet.hasVal === false && elements.progressIndet.box.w > 0 && elements.progressIndet.box.h > 0, `NativeProgress(indet): ${JSON.stringify(elements.progressIndet)}`);
  assert(elements.stepper?.role === "group" && elements.stepper.buttons === 2 && elements.stepper.box.w > 0 && elements.stepper.box.h > 0, `NativeStepper: ${JSON.stringify(elements.stepper)}`);
  assert(elements.select?.tag === "SELECT" && elements.select.options >= 5 && elements.select.box.w > 0 && elements.select.box.h > 0, `NativeSelect: ${JSON.stringify(elements.select)}`);
  assert(elements.segmented?.role === "radiogroup" && elements.segmented.radios === 4 && elements.segmented.box.w > 0 && elements.segmented.box.h > 0, `NativeSegmentedControl: ${JSON.stringify(elements.segmented)}`);
  assert(elements.date?.tag === "INPUT" && elements.date.type === "date" && elements.date.val === "2026-06-15" && elements.date.box.w > 0 && elements.date.box.h > 0, `NativeDatePicker: ${JSON.stringify(elements.date)}`);
  assert(elements.time?.tag === "INPUT" && elements.time.type === "time" && elements.time.val === "09:30" && elements.time.box.w > 0 && elements.time.box.h > 0, `NativeTimePicker: ${JSON.stringify(elements.time)}`);
  assert(elements.color?.tag === "INPUT" && elements.color.type === "color" && elements.color.val === "#294dc2" && elements.color.box.w > 0 && elements.color.box.h > 0, `NativeColorPicker: ${JSON.stringify(elements.color)}`);

  // Capture Desktop Dark screenshots (top, playground top & bottom, both platform tables).
  await cdp.capturePng(path.join(shotsDir, "nv-slice41b-desktop-dark.png"));
  await cdp.eval(`document.querySelector('[data-testid="pg-native-controls-root"]')?.scrollIntoView({ block: "start" })`);
  await new Promise((r) => setTimeout(r, 150));
  await cdp.capturePng(path.join(shotsDir, "nv-slice41b-desktop-dark-pg-top.png"));
  await cdp.eval(`document.querySelector('[data-testid="pg-nc-color"]')?.scrollIntoView({ block: "end" })`);
  await new Promise((r) => setTimeout(r, 150));
  await cdp.capturePng(path.join(shotsDir, "nv-slice41b-desktop-dark-pg.png"));
  await cdp.eval(`document.querySelectorAll('article table')[0]?.scrollIntoView({ block: "center" })`);
  await new Promise((r) => setTimeout(r, 150));
  await cdp.capturePng(path.join(shotsDir, "nv-slice41b-desktop-dark-table.png"));
  await cdp.eval(`document.querySelectorAll('article table')[1]?.scrollIntoView({ block: "center" })`);
  await new Promise((r) => setTimeout(r, 150));
  await cdp.capturePng(path.join(shotsDir, "nv-slice41b-desktop-dark-table2.png"));
  await cdp.eval(`document.querySelectorAll('article table')[2]?.scrollIntoView({ block: "center" })`);
  await new Promise((r) => setTimeout(r, 150));
  await cdp.capturePng(path.join(shotsDir, "nv-slice41b-desktop-dark-table3.png"));

  // Assert all 3 platform mapping tables fit inside the desktop article width with zero horizontal clipping.
  const tableOverflows = await cdp.eval(`Array.from(document.querySelectorAll('article table')).map((t, i) => ({
    index: i,
    overflow: Math.round(t.scrollWidth - (t.parentElement?.clientWidth || t.clientWidth)),
  })).filter((x) => x.overflow > 2)`);
  assert(tableOverflows.length === 0, `Desktop platform tables clipped horizontally: ${JSON.stringify(tableOverflows)}`);

  // Interact live with all 11 native controls and assert live DOM readout badges update!
  const textOf = (tid) => `document.querySelector('[data-testid="${tid}"]')?.textContent?.trim() || ""`;

  // 1. NativeButton
  await realClick(cdp, '[data-testid="pg-nc-button"]');
  await cdp.waitFor(`${textOf("pg-nc-button-readout")}.includes("Presses: 1")`, 3000, "NativeButton readout -> Presses: 1");

  // 2. NativeSwitch
  await realClick(cdp, '[data-testid="pg-nc-switch"]');
  await cdp.waitFor(`${textOf("pg-nc-switch-readout")} === "Off"`, 3000, "NativeSwitch readout -> Off");

  // 3. NativeCheckbox (Indeterminate -> Checked)
  await realClick(cdp, '[data-testid="pg-nc-checkbox"]');
  await cdp.waitFor(`${textOf("pg-nc-checkbox-readout")} === "Checked"`, 3000, "NativeCheckbox readout -> Checked");

  // 4 & 5. NativeSlider -> updates NativeSlider + NativeProgress
  await cdp.eval(`(() => {
    const el = document.querySelector('[data-testid="pg-nc-slider"]');
    el.value = "85";
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  })()`);
  await cdp.waitFor(`${textOf("pg-nc-slider-readout")}.includes("85% · 1 commits")`, 3000, "NativeSlider readout -> 85% · 1 commits");
  await cdp.waitFor(`${textOf("pg-nc-progress-readout")}.includes("85%") && document.querySelector('[data-testid="pg-nc-progress"]')?.value === 85`, 3000, "NativeProgress -> 85");

  // 6. NativeStepper (click increment button)
  await realClick(cdp, '[data-testid="pg-nc-stepper"] button:nth-of-type(2)');
  await cdp.waitFor(`${textOf("pg-nc-stepper-readout")}.includes("4 / 10")`, 3000, "NativeStepper readout -> 4 / 10");

  // 7. NativeSelect
  await cdp.eval(`(() => {
    const el = document.querySelector('[data-testid="pg-nc-select"]');
    el.value = "macos";
    el.dispatchEvent(new Event("change", { bubbles: true }));
  })()`);
  await cdp.waitFor(`${textOf("pg-nc-select-readout")} === "macos"`, 3000, "NativeSelect readout -> macos");

  // 8. NativeSegmentedControl (click 3rd segment "Month")
  await realClick(cdp, '[data-testid="pg-nc-segmented"] [role="radio"]:nth-of-type(3)');
  await cdp.waitFor(`${textOf("pg-nc-segmented-readout")} === "month"`, 3000, "NativeSegmentedControl readout -> month");

  // 9. NativeDatePicker
  await cdp.eval(`(() => {
    const el = document.querySelector('[data-testid="pg-nc-date"]');
    el.value = "2026-09-20";
    el.dispatchEvent(new Event("change", { bubbles: true }));
  })()`);
  await cdp.waitFor(`${textOf("pg-nc-date-readout")} === "2026-09-20"`, 3000, "NativeDatePicker readout -> 2026-09-20");

  // 10. NativeTimePicker + 24h toggle
  await cdp.eval(`(() => {
    const el = document.querySelector('[data-testid="pg-nc-time"]');
    el.value = "14:45";
    el.dispatchEvent(new Event("change", { bubbles: true }));
  })()`);
  await realClick(cdp, '[data-testid="pg-nc-toggle-24h"]');
  await cdp.waitFor(`${textOf("pg-nc-time-readout")} === "14:45 (24h)"`, 3000, "NativeTimePicker readout -> 14:45 (24h)");

  // 11. NativeColorPicker
  await cdp.eval(`(() => {
    const el = document.querySelector('[data-testid="pg-nc-color"]');
    el.value = "#10b981";
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  })()`);
  await cdp.waitFor(`${textOf("pg-nc-color-readout")}.includes("#10b981 · 1 commits")`, 3000, "NativeColorPicker readout -> #10b981 · 1 commits");

  // Wraps toggle updates NativeStepper wraps mode.
  await realClick(cdp, '[data-testid="pg-nc-toggle-wraps"]');
  await cdp.waitFor(`${textOf("pg-nc-stepper-readout")}.includes("wraps=on")`, 3000, "Wraps toggle -> wraps=on");

  // Disabled toggle disables controls so clicks are ignored.
  await realClick(cdp, '[data-testid="pg-nc-toggle-disabled"]');
  await cdp.waitFor(
    `${textOf("pg-nc-mode-badge")} === "State: Disabled" && document.querySelector('[data-testid="pg-nc-button"]')?.disabled === true`,
    3000,
    "Disabled toggle -> State: Disabled"
  );
  await realClick(cdp, '[data-testid="pg-nc-button"]');
  await new Promise((r) => setTimeout(r, 150));
  const pressesWhileDisabled = await cdp.eval(textOf("pg-nc-button-readout"));
  assert(pressesWhileDisabled === "Presses: 1", `Disabled NativeButton must ignore clicks, got ${JSON.stringify(pressesWhileDisabled)}`);

  // Reset restores defaults cleanly.
  await realClick(cdp, '[data-testid="pg-nc-reset"]');
  await cdp.waitFor(
    `${textOf("pg-nc-button-readout")}.includes("Presses: 0") && ${textOf("pg-nc-color-readout")}.includes("#294dc2 · 0 commits") && ${textOf("pg-nc-mode-badge")} === "State: Interactive" && ${textOf("pg-nc-stepper-readout")}.includes("wraps=off")`,
    3000,
    "Reset button restores defaults"
  );

  // Desktop Light screenshot.
  await emulateScheme(cdp, "light");
  await cdp.waitFor(`window.__NV_DOCS__.dark_mode === false`, 4000, "switch to desktop light");
  await cdp.eval(`document.querySelector('[data-testid="docs-main-scroll"]')?.scrollTo(0, 0)`);
  await new Promise((r) => setTimeout(r, 150));
  await cdp.capturePng(path.join(shotsDir, "nv-slice41b-desktop-light.png"));
  await cdp.eval(`document.querySelector('[data-testid="pg-nc-select"]')?.scrollIntoView({ block: "center" })`);
  await new Promise((r) => setTimeout(r, 150));
  await cdp.capturePng(path.join(shotsDir, "nv-slice41b-desktop-light-pg.png"));

  assert(cdp.consoleErrors.length === 0, `native-controls desktop console errors: ${cdp.consoleErrors.join(" | ")}`);
  assert(cdp.pageErrors.length === 0, `native-controls desktop page errors: ${cdp.pageErrors.join(" | ")}`);
  cdp.close();

  // Mobile 390x844 QA (zero horizontal overflow + screenshots).
  const { cdp: mob } = await createPageCdp(debugPort);
  await mob.setViewport(390, 844, true, 2);
  await emulateScheme(mob, "dark");
  await mob.navigate(`${origin}/docs/guides/native-controls/`);
  await waitHydrated(mob, "/docs/guides/native-controls mobile dark");
  const mobInfo = await mob.eval(`({
    mismatches: window.__NV_DOCS__.mismatches,
    docOverflow: document.documentElement.scrollWidth - window.innerWidth,
    mainOverflow: (() => {
      const m = document.querySelector('[data-testid="docs-main-scroll"]');
      return m ? m.scrollWidth - m.clientWidth : 0;
    })(),
  })`);
  assert(mobInfo.mismatches === 0, `mobile native-controls mismatches=${mobInfo.mismatches}`);
  assert(mobInfo.docOverflow <= 0, `mobile native-controls docOverflow=${mobInfo.docOverflow}`);
  assert(mobInfo.mainOverflow <= 0, `mobile native-controls mainOverflow=${mobInfo.mainOverflow}`);
  await mob.capturePng(path.join(shotsDir, "nv-slice41b-mobile-dark.png"));
  await mob.eval(`document.querySelector('[data-testid="pg-nc-slider"]')?.scrollIntoView({ block: "center" })`);
  await new Promise((r) => setTimeout(r, 150));
  await mob.capturePng(path.join(shotsDir, "nv-slice41b-mobile-pg.png"));
  await emulateScheme(mob, "light");
  await mob.waitFor(`window.__NV_DOCS__.dark_mode === false`, 4000, "switch to mobile light");
  await mob.capturePng(path.join(shotsDir, "nv-slice41b-mobile-light-pg.png"));
  assert(mob.consoleErrors.length === 0, `mobile native-controls console errors: ${mob.consoleErrors.join(" | ")}`);
  assert(mob.pageErrors.length === 0, `mobile native-controls page errors: ${mob.pageErrors.join(" | ")}`);
  mob.close();

  console.log("    ✓ All 11 semantic native controls rendered, interacted live, and verified across Desktop Light/Dark + Mobile 390x844");
}
