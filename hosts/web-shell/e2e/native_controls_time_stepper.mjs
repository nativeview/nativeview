/**
 * Live Chrome CDP behavioral + focus-preservation checks for Rows 10–11
 * (`NativeTimePicker` and `NativeStepper`) in Kitchen Sink's `NativeControlsCard`.
 */

export async function verifyTimeAndStepperInitialDom(cdp, evalJs, q) {
  const dom = await evalJs(
    cdp,
    `(() => {
      const tp = ${q("ks-native-time-picker")};
      const tpRect = tp ? tp.getBoundingClientRect() : null;
      const st = ${q("ks-native-stepper")};
      const stRect = st ? st.getBoundingClientRect() : null;
      const stBtns = st ? [...st.querySelectorAll('button[data-nv-stepper-op]')].map((b) => ({
        op: b.getAttribute("data-nv-stepper-op"),
        type: b.getAttribute("type"),
        disabled: b.disabled,
        ariaLabel: b.getAttribute("aria-label"),
      })) : [];
      return {
        tp: {
          tag: tp?.tagName,
          type: tp?.type,
          dataAttr: tp?.getAttribute("data-nv-time-picker"),
          value: tp?.value,
          min: tp?.min,
          max: tp?.max,
          step: tp?.step,
          w: tpRect?.width || 0,
          h: tpRect?.height || 0,
        },
        st: {
          tag: st?.tagName,
          role: st?.getAttribute("role"),
          hasDataAttr: Boolean(st?.hasAttribute("data-nv-stepper")),
          hasOuterTabindex: Boolean(st?.hasAttribute("tabindex")),
          className: st?.className || "",
          w: stRect?.width || 0,
          h: stRect?.height || 0,
          buttons: stBtns,
        },
      };
    })()`
  );

  if (
    dom.tp.tag !== "INPUT" ||
    dom.tp.type !== "time" ||
    dom.tp.dataAttr !== "true" ||
    dom.tp.value !== "09:30" ||
    dom.tp.min !== "08:00" ||
    dom.tp.max !== "18:00" ||
    dom.tp.step !== "60" ||
    !(dom.tp.w > 0 && dom.tp.h > 0)
  ) {
    throw new Error(`NativeTimePicker initial DOM wrong: ${JSON.stringify(dom.tp)}`);
  }
  if (
    dom.st.tag !== "DIV" ||
    dom.st.role !== "group" ||
    !dom.st.hasDataAttr ||
    dom.st.hasOuterTabindex ||
    !dom.st.className.includes("nv-stepper") ||
    !(dom.st.w > 0 && dom.st.h > 0) ||
    dom.st.buttons.length !== 2 ||
    dom.st.buttons[0].op !== "dec" ||
    dom.st.buttons[1].op !== "inc" ||
    dom.st.buttons[0].disabled !== false ||
    dom.st.buttons[1].disabled !== false
  ) {
    throw new Error(`NativeStepper initial DOM wrong: ${JSON.stringify(dom.st)}`);
  }
}

export async function verifyTimeAndStepperForwardAndReverse({
  cdp,
  evalJs,
  waitForCondition,
  clickElement,
  key,
  q,
  waitStatus,
}) {
  // 3i. NativeTimePicker: user edit updates live readout & status; out-of-range clamps + snaps back.
  await evalJs(
    cdp,
    `(() => {
      const tp = ${q("ks-native-time-picker")};
      tp.scrollIntoView({ block: 'center' });
      tp.focus();
      tp.value = "14:15";
      tp.dispatchEvent(new Event("change", { bubbles: true }));
    })()`
  );
  await waitStatus("time=14:15 ");
  await waitForCondition(
    cdp,
    "NativeTimePicker synced readouts to 14:15 / 2:15 PM",
    `() => ${q("ks-native-time-picker")}?.value === "14:15"
      && (${q("ks-native-time-readout")}?.textContent || "").trim() === "14:15"
      && (${q("ks-styled-time-readout")}?.textContent || "").trim() === "2:15 PM"`
  );

  // Out-of-range edit (22:00 > max 18:00) clamps to 18:00 and snaps back DOM .value.
  await evalJs(
    cdp,
    `(() => {
      const tp = ${q("ks-native-time-picker")};
      tp.value = "22:00";
      tp.dispatchEvent(new Event("change", { bubbles: true }));
    })()`
  );
  await waitStatus("time=18:00 ");
  await waitForCondition(
    cdp,
    "NativeTimePicker clamped out-of-range 22:00 to 18:00 with DOM snapback",
    `() => ${q("ks-native-time-picker")}?.value === "18:00"
      && (${q("ks-native-time-readout")}?.textContent || "").trim() === "18:00"`
  );

  // Reverse sync: styled preset 08:00 + 24h format toggle.
  await clickElement(cdp, q("ks-styled-time-preset-0800"), "Click Styled 08:00 preset (reverse sync)");
  await waitStatus("time=08:00 ");
  await waitForCondition(
    cdp,
    "NativeTimePicker IDL .value synced to 08:00",
    `() => ${q("ks-native-time-picker")}?.value === "08:00"
      && (${q("ks-native-time-readout")}?.textContent || "").trim() === "08:00"`
  );
  await clickElement(cdp, q("ks-styled-time-24h-toggle"), "Toggle 24h time format");
  await waitStatus("time=08:00 time_24h=1");
  await waitForCondition(
    cdp,
    "Styled time readout switched to 24h format",
    `() => (${q("ks-styled-time-readout")}?.textContent || "").trim() === "08:00"`
  );
  console.log("    PASS NativeTimePicker edit, clamp/snapback, and reverse-sync presets + 24h toggle");

  // 3j. NativeStepper: + / - pointer clicks, keyboard stepping, boundary clamp + focus preservation.
  const decSel = `${q("ks-native-stepper")}.querySelector('button[data-nv-stepper-op="dec"]')`;
  const incSel = `${q("ks-native-stepper")}.querySelector('button[data-nv-stepper-op="inc"]')`;

  await clickElement(cdp, incSel, "Click NativeStepper +");
  await waitStatus("stepper=4 stepper_commits=1");
  await waitForCondition(
    cdp,
    "NativeStepper readout updated to 4",
    `() => (${q("ks-native-stepper-readout")}?.textContent || "").trim() === "4"
      && (${q("ks-styled-stepper-readout")}?.textContent || "").trim() === "4 / 10"`
  );

  await clickElement(cdp, decSel, "Click NativeStepper -");
  await waitStatus("stepper=3 stepper_commits=2");

  // Keyboard stepping: ArrowUp (3 -> 4), Home (4 -> 0), ArrowUp (0 -> 1).
  await evalJs(cdp, `${incSel}.scrollIntoView({ block: 'center' }); ${incSel}.focus()`);
  await key("ArrowUp");
  await waitStatus("stepper=4 ");
  await key("Home");
  await waitStatus("stepper=0 ");
  await waitForCondition(
    cdp,
    "NativeStepper dec button disabled at min=0",
    `() => ${decSel}?.disabled === true && ${incSel}?.disabled === false`
  );
  await key("ArrowUp");
  await waitStatus("stepper=1 ");
  await waitForCondition(
    cdp,
    "NativeStepper dec button re-enabled at 1",
    `() => ${decSel}?.disabled === false`
  );

  // Boundary focus preservation at lower bound (1 -> 0 while dec button is focused):
  // disabling dec must transfer focus to inc instead of dropping to document.body.
  await evalJs(cdp, `${decSel}.focus()`);
  await key("Enter");
  await waitStatus("stepper=0 ");
  await waitForCondition(
    cdp,
    "NativeStepper lower-boundary disable preserved focus onto inc button",
    `() => ${decSel}?.disabled === true
      && document.activeElement === ${incSel}
      && document.activeElement !== document.body`
  );

  // Boundary focus preservation at upper bound (End while inc button is focused):
  // disabling inc must transfer focus to dec instead of dropping to document.body.
  await key("End");
  await waitStatus("stepper=10 ");
  await waitForCondition(
    cdp,
    "NativeStepper upper-boundary disable preserved focus onto dec button",
    `() => ${incSel}?.disabled === true
      && document.activeElement === ${decSel}
      && document.activeElement !== document.body`
  );

  // Symmetric Home jump (10 -> 0 while dec is focused and inc is disabled):
  // re-enabling inc before focus transfer must move focus onto inc instead of document.body.
  await key("Home");
  await waitStatus("stepper=0 ");
  await waitForCondition(
    cdp,
    "NativeStepper symmetric Home jump (10 -> 0) preserved focus onto inc button",
    `() => ${decSel}?.disabled === true
      && ${incSel}?.disabled === false
      && document.activeElement === ${incSel}
      && document.activeElement !== document.body`
  );

  // Return to upper bound (0 -> 10) for reverse-sync styled dec/inc checks.
  await key("End");
  await waitStatus("stepper=10 ");
  await waitForCondition(
    cdp,
    "NativeStepper returned to max=10 with focus on dec",
    `() => ${incSel}?.disabled === true && document.activeElement === ${decSel}`
  );

  // Reverse sync + wraps toggle: styled dec/inc must not steal focus into ks-native-stepper,
  // and enabling wraps re-enables inc and wraps 10 -> 0.
  await clickElement(cdp, q("ks-styled-stepper-dec"), "Click Styled stepper - (reverse sync)");
  await waitStatus("stepper=9 ");
  await waitForCondition(cdp, "NativeStepper inc re-enabled at 9", `() => ${incSel}?.disabled === false`);

  await clickElement(cdp, q("ks-styled-stepper-inc"), "Click Styled stepper + (reverse sync)");
  await waitStatus("stepper=10 ");
  await waitForCondition(
    cdp,
    "NativeStepper inc disabled at 10 without stealing focus into ks-native-stepper",
    `() => ${incSel}?.disabled === true
      && !${q("ks-native-stepper")}?.contains(document.activeElement)`
  );

  await clickElement(cdp, q("ks-styled-stepper-wraps-toggle"), "Enable stepper wrapping");
  await waitForCondition(
    cdp,
    "NativeStepper inc re-enabled when wraps=true",
    `() => ${incSel}?.disabled === false`
  );
  await clickElement(cdp, incSel, "Click NativeStepper + at max=10 with wraps=true");
  await waitStatus("stepper=0 ");
  // Turn wrapping back off so stepper starts clean for subsequent Tab checks (dec disabled at 0, inc enabled).
  await clickElement(cdp, q("ks-styled-stepper-wraps-toggle"), "Disable stepper wrapping");
  await clickElement(cdp, incSel, "Step to 1 so both stepper buttons are enabled for Tab QA");
  await waitStatus("stepper=1 ");
  console.log("    PASS NativeStepper click, keyboard stepping, boundary focus preservation, and wraps reverse sync");
}
