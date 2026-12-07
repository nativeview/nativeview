/**
 * Live Chrome CDP probes for `nativeview-tv-web` (`WebTvController` + `WebBackend` key routing):
 *   1. Non-modal `show()` `<dialog>` trapped only when `aria-modal="true"` is set
 *   2. ARIA bottom-sheet (`role="dialog" aria-modal="true"`) focus trap (active when shown, off when hidden)
 *   3. Foreign `<dialog>` outside the surface keeps browser-native arrow & Escape handling
 *   4. Page `preventDefault()` beats TV spatial navigation
 *   5. Select (`Enter` & remote OK) on a focused `<dialog tabindex="-1">` never synthesizes a click
 *   6. 500 and 2,000-focusable DOM collect + spatial-move timing budget
 *   7. Re-entrancy probe asserting `focusin` saw engine free and action handler saw both `Select` and `Back`
 *   8. Native `<input type=radio>` (inside `role="radiogroup"`) and `<input type=range>` TV-owned
 *      axis separation under a live app `KeyDown` listener (`defaultPrevented === false` for native arrows)
 */

function assert(cond, msg) {
  if (!cond) throw new Error(msg);
}

export async function runTvLiveProbesSuite({ cdp, evalJs, pressKey }) {
  console.log("==> [TV Live Probes] Running 7 Chrome CDP TV probes + native radio/range axis checks...");

  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 1280,
    height: 840,
    deviceScaleFactor: 1,
    mobile: false,
  });

  const mountRes = await evalJs(cdp, `window.__nvWasmMod.nv_probe_tv_mount()`);
  assert(
    typeof mountRes === "string" && mountRes.startsWith("PASS:"),
    `nv_probe_tv_mount failed: ${mountRes}`
  );

  const activeId = () => evalJs(cdp, `document.activeElement?.id || ""`);

  try {
    // -----------------------------------------------------------------------
    // 1. Non-modal `show()` dialog trapped ONLY by `aria-modal="true"`
    // -----------------------------------------------------------------------
    await evalJs(
      cdp,
      `(() => {
        const dlg = document.getElementById("tv-nonmodal-dialog");
        dlg.removeAttribute("aria-modal");
        dlg.show();
        document.getElementById("tv-nm-1").focus();
      })()`
    );
    assert((await activeId()) === "tv-nm-1", `Expected tv-nm-1 focused, got ${await activeId()}`);
    // Without aria-modal, ArrowLeft must escape the non-modal dialog onto the main page!
    await pressKey(cdp, { key: "ArrowLeft", code: "ArrowLeft", windowsVirtualKeyCode: 37 });
    const escaped = await evalJs(
      cdp,
      `({
        id: document.activeElement?.id || "",
        inside: Boolean(document.getElementById("tv-nonmodal-dialog")?.contains(document.activeElement)),
      })`
    );
    assert(
      !escaped.inside && escaped.id.length > 0,
      `Non-modal show() dialog without aria-modal must NOT trap focus: ${JSON.stringify(escaped)}`
    );

    // Adding `aria-modal="true"` to the same `show()` dialog MUST now trap focus inside it!
    await evalJs(
      cdp,
      `(() => {
        const dlg = document.getElementById("tv-nonmodal-dialog");
        dlg.setAttribute("aria-modal", "true");
        document.getElementById("tv-nm-1").focus();
      })()`
    );
    await pressKey(cdp, { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
    assert((await activeId()) === "tv-nm-2", `Expected ArrowRight -> tv-nm-2 inside aria-modal dialog, got ${await activeId()}`);
    for (const [key, code, vk] of [
      ["ArrowLeft", "ArrowLeft", 37],
      ["ArrowLeft", "ArrowLeft", 37],
      ["ArrowUp", "ArrowUp", 38],
      ["ArrowDown", "ArrowDown", 40],
    ]) {
      await pressKey(cdp, { key, code, windowsVirtualKeyCode: vk });
      const inside = await evalJs(
        cdp,
        `Boolean(document.getElementById("tv-nonmodal-dialog")?.contains(document.activeElement))`
      );
      assert(inside, `show() dialog with aria-modal=true leaked focus on ${key}: active=${await activeId()}`);
    }
    await evalJs(
      cdp,
      `(() => {
        const dlg = document.getElementById("tv-nonmodal-dialog");
        dlg.removeAttribute("aria-modal");
        dlg.close();
      })()`
    );

    // -----------------------------------------------------------------------
    // 2. ARIA bottom-sheet (`role="dialog" aria-modal="true"`) trap
    // -----------------------------------------------------------------------
    const sheetHiddenDisplay = await evalJs(
      cdp,
      `getComputedStyle(document.getElementById("tv-bottom-sheet")).display`
    );
    assert(
      sheetHiddenDisplay === "none",
      `Expected hidden #tv-bottom-sheet to have display:none, got ${sheetHiddenDisplay}`
    );
    await evalJs(
      cdp,
      `(() => {
        const sheet = document.getElementById("tv-bottom-sheet");
        sheet.hidden = false;
        document.getElementById("tv-sheet-a").focus();
      })()`
    );
    await pressKey(cdp, { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
    assert((await activeId()) === "tv-sheet-b", `Expected tv-sheet-b inside ARIA bottom sheet, got ${await activeId()}`);
    for (const [key, code, vk] of [
      ["ArrowUp", "ArrowUp", 38],
      ["ArrowDown", "ArrowDown", 40],
      ["ArrowLeft", "ArrowLeft", 37],
      ["ArrowLeft", "ArrowLeft", 37],
    ]) {
      await pressKey(cdp, { key, code, windowsVirtualKeyCode: vk });
      const inside = await evalJs(
        cdp,
        `Boolean(document.getElementById("tv-bottom-sheet")?.contains(document.activeElement))`
      );
      assert(inside, `ARIA bottom sheet leaked focus on ${key}: active=${await activeId()}`);
    }
    // Hiding the bottom sheet lifts the trap immediately.
    await evalJs(
      cdp,
      `(() => {
        document.getElementById("tv-bottom-sheet").hidden = true;
        document.getElementById("tv-a").focus();
      })()`
    );
    await pressKey(cdp, { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
    assert((await activeId()) === "tv-b", `Expected tv-b after hiding ARIA bottom sheet, got ${await activeId()}`);

    // -----------------------------------------------------------------------
    // 3. Foreign modal outside the surface keeps browser-native keys
    // -----------------------------------------------------------------------
    await evalJs(
      cdp,
      `(() => {
        const foreign = document.createElement("dialog");
        foreign.id = "tv-foreign-dialog";
        foreign.innerHTML = '<input id="tv-foreign-input" value="hello"><button id="tv-foreign-btn">OK</button>';
        document.body.appendChild(foreign);
        window.__tvForeignEvents = [];
        window.__tvForeignObserver = (ev) => {
          if (foreign.contains(ev.target)) {
            window.__tvForeignEvents.push({ key: ev.key, prevented: ev.defaultPrevented });
          }
        };
        window.addEventListener("keydown", window.__tvForeignObserver);
        foreign.showModal();
        document.getElementById("tv-foreign-btn").focus();
      })()`
    );
    await pressKey(cdp, { key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40 });
    await pressKey(cdp, { key: "ArrowLeft", code: "ArrowLeft", windowsVirtualKeyCode: 37 });
    const foreignAfterArrows = await evalJs(
      cdp,
      `({
        insideForeign: Boolean(document.getElementById("tv-foreign-dialog")?.contains(document.activeElement)),
        insideSurface: Boolean(document.getElementById("nv-tv-probe")?.contains(document.activeElement)),
        events: window.__tvForeignEvents.slice(),
      })`
    );
    assert(
      foreignAfterArrows.insideForeign &&
        !foreignAfterArrows.insideSurface &&
        foreignAfterArrows.events.length === 2 &&
        foreignAfterArrows.events.every((e) => !e.prevented),
      `Foreign modal outside surface lost native keys: ${JSON.stringify(foreignAfterArrows)}`
    );
    await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    const foreignClosed = await evalJs(
      cdp,
      `(() => {
        const foreign = document.getElementById("tv-foreign-dialog");
        const open = Boolean(foreign?.open);
        window.removeEventListener("keydown", window.__tvForeignObserver);
        foreign?.remove();
        delete window.__tvForeignObserver;
        delete window.__tvForeignEvents;
        return !open;
      })()`
    );
    assert(foreignClosed, "Trusted Escape must close foreign modal natively");

    // -----------------------------------------------------------------------
    // 4. Page `preventDefault()` beats TV spatial navigation
    // -----------------------------------------------------------------------
    await evalJs(
      cdp,
      `(() => {
        const a = document.getElementById("tv-a");
        a.focus();
        window.__tvPagePrevent = (ev) => {
          if (ev.key === "ArrowRight") ev.preventDefault();
        };
        a.addEventListener("keydown", window.__tvPagePrevent);
      })()`
    );
    await pressKey(cdp, { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
    assert(
      (await activeId()) === "tv-a",
      `Page preventDefault() must beat TV ArrowRight, got active=${await activeId()}`
    );
    await evalJs(
      cdp,
      `(() => {
        const a = document.getElementById("tv-a");
        a.removeEventListener("keydown", window.__tvPagePrevent);
        delete window.__tvPagePrevent;
      })()`
    );
    await pressKey(cdp, { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
    assert(
      (await activeId()) === "tv-b",
      `After removing page preventDefault(), ArrowRight must move to tv-b, got ${await activeId()}`
    );

    // -----------------------------------------------------------------------
    // 5. Select on a `<dialog>` never clicks it
    // -----------------------------------------------------------------------
    await evalJs(
      cdp,
      `(() => {
        const dlg = document.getElementById("tv-dialog");
        window.__tvDialogClicks = 0;
        window.__tvOnDlgClick = () => { window.__tvDialogClicks += 1; };
        dlg.addEventListener("click", window.__tvOnDlgClick);
        dlg.showModal();
        dlg.focus();
      })()`
    );
    assert((await activeId()) === "tv-dialog", `Expected tv-dialog focused, got ${await activeId()}`);
    await pressKey(cdp, { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
    await evalJs(
      cdp,
      `document.getElementById("tv-dialog").dispatchEvent(new KeyboardEvent("keydown", {
        key: "Select", code: "Select", keyCode: 23, bubbles: true, cancelable: true
      }))`
    );
    const dlgClicks = await evalJs(
      cdp,
      `(() => {
        const dlg = document.getElementById("tv-dialog");
        const count = window.__tvDialogClicks;
        dlg.removeEventListener("click", window.__tvOnDlgClick);
        dlg.close();
        delete window.__tvDialogClicks;
        delete window.__tvOnDlgClick;
        return count;
      })()`
    );
    assert(dlgClicks === 0, `Select on <dialog> must never click it (got ${dlgClicks} clicks)`);

    // -----------------------------------------------------------------------
    // 6. Native `<input type=radio>` & `<input type=range>` TV-owned axes
    //    under a live app `KeyDown` listener (`defaultPrevented === false`)
    // -----------------------------------------------------------------------
    await evalJs(
      cdp,
      `(() => {
        const r1 = document.getElementById("tv-radio-1");
        r1.checked = true;
        r1.focus();
        window.__tvNativeKeyEvents = [];
        window.__tvObserveNative = (ev) => {
          window.__tvNativeKeyEvents.push({
            id: ev.target?.id || "",
            key: ev.key,
            prevented: ev.defaultPrevented,
          });
        };
        // Registered on window in bubble phase after nv_probe_tv_mount(), so DOM FIFO
        // guarantees it runs strictly after document_host/keys.rs window keydown listener.
        window.addEventListener("keydown", window.__tvObserveNative);
      })()`
    );
    await pressKey(cdp, { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
    const radioState = await evalJs(
      cdp,
      `({
        active: document.activeElement?.id || "",
        r2Checked: Boolean(document.getElementById("tv-radio-2")?.checked),
        last: window.__tvNativeKeyEvents.at(-1),
      })`
    );
    assert(
      radioState.active === "tv-radio-2" &&
        radioState.r2Checked &&
        radioState.last?.prevented === false,
      `Native <input type=radio> ArrowRight must stay browser-native (no preventDefault): ${JSON.stringify(radioState)}`
    );

    await evalJs(
      cdp,
      `(() => {
        const rng = document.getElementById("tv-range");
        rng.value = "5";
        rng.focus();
      })()`
    );
    await pressKey(cdp, { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
    const rangeRight = await evalJs(
      cdp,
      `({
        active: document.activeElement?.id || "",
        val: document.getElementById("tv-range")?.value,
        last: window.__tvNativeKeyEvents.at(-1),
      })`
    );
    assert(
      rangeRight.active === "tv-range" &&
        rangeRight.val === "6" &&
        rangeRight.last?.prevented === false,
      `Native <input type=range> ArrowRight must step natively without preventDefault: ${JSON.stringify(rangeRight)}`
    );
    await pressKey(cdp, { key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40 });
    const afterRange = await activeId();
    assert(
      afterRange === "tv-after-range",
      `ArrowDown on non-text-like <input type=range> must navigate spatially to tv-after-range, got ${afterRange}`
    );
    await evalJs(
      cdp,
      `(() => {
        window.removeEventListener("keydown", window.__tvObserveNative);
        delete window.__tvObserveNative;
        delete window.__tvNativeKeyEvents;
      })()`
    );

    // -----------------------------------------------------------------------
    // 7. Re-entrancy probe asserting `focusin` saw engine free & handler saw `Select` + `Back`
    // -----------------------------------------------------------------------
    await evalJs(cdp, `document.getElementById("tv-a").focus()`);
    await pressKey(cdp, { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
    await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    const reentryRes = await evalJs(cdp, `window.__nvWasmMod.nv_probe_tv_reentrancy()`);
    assert(
      typeof reentryRes === "string" &&
        reentryRes.startsWith("PASS:") &&
        reentryRes.includes('"Select"') &&
        reentryRes.includes('"Back"'),
      `Re-entrancy probe expected PASS with Select & Back, got: ${reentryRes}`
    );

    // -----------------------------------------------------------------------
    // 8. 500 & 2,000-focusable DOM collect + move timing budget
    // -----------------------------------------------------------------------
    const benchBudgets = [
      { count: 500, maxMedianMs: 40 },
      { count: 2000, maxMedianMs: 160 },
    ];
    const timings = [];
    for (const { count, maxMedianMs } of benchBudgets) {
      const res = await evalJs(
        cdp,
        `(() => {
          const host = document.getElementById("tv-bench-host");
          const cols = 20;
          const parts = ['<div style="display:grid;grid-template-columns:repeat(20,42px);gap:2px">'];
          for (let i = 0; i < ${count}; i++) {
            parts.push('<button data-nv-id="' + (10000 + i) + '" id="tv-bench-' + i + '" style="width:40px;height:20px;margin:0;padding:0">' + i + '</button>');
          }
          parts.push('</div>');
          host.innerHTML = parts.join("");
          document.getElementById("tv-bench-0").focus();

          const sendArrow = (key, keyCode) => {
            const t0 = performance.now();
            document.activeElement.dispatchEvent(new KeyboardEvent("keydown", {
              key, code: key, keyCode, bubbles: true, cancelable: true,
            }));
            return performance.now() - t0;
          };

          // Warm-up move.
          sendArrow("ArrowRight", 39);
          const samples = [];
          let ok = document.activeElement?.id === "tv-bench-1";
          for (let step = 2; step <= 6; step++) {
            samples.push(sendArrow("ArrowRight", 39));
            if (document.activeElement?.id !== "tv-bench-" + step) ok = false;
          }
          for (let row = 1; row <= 5; row++) {
            samples.push(sendArrow("ArrowDown", 40));
            if (document.activeElement?.id !== "tv-bench-" + (6 + row * cols)) ok = false;
          }
          host.innerHTML = "";
          samples.sort((a, b) => a - b);
          const medianMs = samples[Math.floor(samples.length / 2)];
          return { count: ${count}, ok, medianMs: Number(medianMs.toFixed(2)), maxMs: Number(samples.at(-1).toFixed(2)) };
        })()`
      );
      assert(
        res.ok && res.medianMs <= maxMedianMs,
        `TV ${count}-focusable timing/accuracy failed (budget <= ${maxMedianMs}ms): ${JSON.stringify(res)}`
      );
      timings.push(`${count}=${res.medianMs}ms`);
    }

    console.log(
      `    PASS TV Live Probes (non-modal show()+aria-modal, ARIA bottom-sheet, foreign modal, page preventDefault, dialog Select, radio/range native keys, ${reentryRes}, bench: ${timings.join(", ")})`
    );
  } finally {
    const unmountRes = await evalJs(cdp, `window.__nvWasmMod.nv_probe_tv_unmount()`);
    assert(
      typeof unmountRes === "string" && unmountRes.startsWith("PASS:"),
      `nv_probe_tv_unmount failed: ${unmountRes}`
    );
  }
}
