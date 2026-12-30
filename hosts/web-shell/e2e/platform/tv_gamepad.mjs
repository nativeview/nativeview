/**
 * Live Chrome CDP E2E suite for:
 *   A. Kitchen Sink TV D-Pad Dogfood (`?tv=1` + live `#nv-tv-toggle`, real `data-nv-focus-group`
 *      shelves, `data-nv-next-right` directional hints, text-input safety, zero-leak uninstall)
 *   B. Live Gamepad E2E via injected Standard Gamepad `navigator.getGamepads()` harness
 *      (D-Pad 12..15, A=0, B=1, LB/RB=4/5, left stick axes 0/1 deadzone + strong tilt + hold-repeat,
 *      modal dialog trapping + B dismissal, and zero polling / zero leaks after disable & disconnect)
 *   C. Live Samsung Tizen (`10009`, `10182`, `10252`, `415`, `19`, `413`, `412`, `417`, `403..406`,
 *      `427`/`428`, `457` + `registerKeyBatch` + `exit()`) & LG webOS (`461`, `33`/`34`, media,
 *      colors, `457` + `platformBack()`) key-code validation via real CDP UA emulation.
 */

import { runTvRemoteKeySuite, sendTvRemoteKey } from "./tv_remote.mjs";

function assert(cond, msg) {
  if (!cond) throw new Error(msg);
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function nextFrames(cdp, evalJs, count = 2) {
  await evalJs(
    cdp,
    `new Promise((resolve) => {
      let rem = ${count};
      const step = () => (--rem <= 0 ? resolve(true) : requestAnimationFrame(step));
      requestAnimationFrame(step);
    })`
  );
}

async function installMockGamepadHarness(cdp, evalJs) {
  await evalJs(
    cdp,
    `(() => {
      const origGetGamepads = navigator.getGamepads ? navigator.getGamepads.bind(navigator) : () => [];
      const buttonPressed = new Array(17).fill(false);
      const axes = [0, 0, 0, 0];
      let connected = false;
      let pollCount = 0;

      const makeButton = (idx) => {
        const btn = Object.create(GamepadButton.prototype);
        Object.defineProperties(btn, {
          pressed: { get: () => buttonPressed[idx], enumerable: true },
          touched: { get: () => buttonPressed[idx], enumerable: true },
          value: { get: () => (buttonPressed[idx] ? 1.0 : 0.0), enumerable: true },
        });
        return btn;
      };
      const buttons = Array.from({ length: 17 }, (_, i) => makeButton(i));
      const pad = Object.create(Gamepad.prototype);
      Object.defineProperties(pad, {
        id: { get: () => "Mock Standard Gamepad (VENDOR: 045e PRODUCT: 02ea)", enumerable: true },
        index: { get: () => 0, enumerable: true },
        connected: { get: () => connected, enumerable: true },
        mapping: { get: () => "standard", enumerable: true },
        timestamp: { get: () => performance.now(), enumerable: true },
        buttons: { get: () => buttons, enumerable: true },
        axes: { get: () => axes.slice(), enumerable: true },
      });

      Object.defineProperty(navigator, "getGamepads", {
        configurable: true,
        value: () => {
          pollCount += 1;
          return connected ? [pad, null, null, null] : [null, null, null, null];
        },
      });

      window.__mockGamepad = {
        connect() {
          connected = true;
          window.dispatchEvent(new Event("gamepadconnected"));
        },
        disconnect() {
          connected = false;
          buttonPressed.fill(false);
          axes.fill(0);
          window.dispatchEvent(new Event("gamepaddisconnected"));
        },
        setButton(idx, down) {
          buttonPressed[idx] = Boolean(down);
        },
        setAxes(x, y = 0) {
          axes[0] = x;
          axes[1] = y;
        },
        releaseAll() {
          buttonPressed.fill(false);
          axes.fill(0);
        },
        pollCount() {
          return pollCount;
        },
        restore() {
          connected = false;
          Object.defineProperty(navigator, "getGamepads", {
            configurable: true,
            value: origGetGamepads,
          });
        },
      };
      return true;
    })()`
  );
}

export async function runTvGamepadE2eSuite({
  cdp,
  baseUrl,
  evalJs,
  waitForCondition,
  clickElement,
  pressKey,
  typeIntoInput,
}) {
  console.log("==> [TV/Gamepad] Testing Kitchen Sink TV Dogfood, Live Gamepad & Tizen/webOS Key-Codes...");

  const activeTid = () =>
    evalJs(
      cdp,
      `document.activeElement?.getAttribute("data-testid") || document.activeElement?.id || ""`
    );

  // =========================================================================
  // A. Kitchen Sink TV Dogfood (`?app=kitchen-sink&ws=off&reset=1&tv=1`)
  // =========================================================================
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 1280,
    height: 840,
    deviceScaleFactor: 1,
    mobile: false,
  });
  await cdp.send("Page.navigate", { url: `${baseUrl}/?app=kitchen-sink&ws=off&reset=1&tv=1` });
  await waitForCondition(
    cdp,
    "Kitchen Sink mounted with TV D-Pad mode active via ?tv=1",
    () =>
      window.__nvController?.app_name === "KitchenSinkApp" &&
      window.__nvController?.tv_mode_enabled?.() === true &&
      document.getElementById("app")?.getAttribute("data-nv-tv-mode") === "1" &&
      document.getElementById("nv-tv-toggle")?.dataset.active === "true"
  );

  // Verify real NV HtmlDataAttrs rendered shelves & directional hints into the DOM.
  const domHints = await evalJs(
    cdp,
    `({
      toolbar: Boolean(document.querySelector('[data-testid="ks-toolbar"][data-nv-focus-group="ks-toolbar"]')),
      sidebar: Boolean(document.querySelector('[data-testid="ks-desktop-sidebar"][data-nv-focus-group="ks-sidebar"]')),
      counterShelf: Boolean(document.querySelector('[data-nv-focus-group="ks-counter-shelf"]')),
      buttonsShelf: Boolean(document.querySelector('[data-nv-focus-group="ks-buttons-shelf"]')),
      nextRight: document.getElementById("ks-nav-overview")?.getAttribute("data-nv-next-right") || "",
    })`
  );
  assert(
    domHints.toolbar &&
      domHints.sidebar &&
      domHints.counterShelf &&
      domHints.buttonsShelf &&
      domHints.nextRight === "ks-counter-inc",
    `Kitchen Sink missing real TV shelf/hint attributes: ${JSON.stringify(domHints)}`
  );

  // Focus sidebar Overview item -> trusted CDP ArrowRight follows `data-nv-next-right` to `#ks-counter-inc`.
  await evalJs(cdp, `document.getElementById("ks-nav-overview").focus()`);
  await pressKey(cdp, { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
  assert((await activeTid()) === "ks-counter-inc", `Expected ArrowRight -> ks-counter-inc, got ${await activeTid()}`);

  // Trusted Enter activates `#ks-counter-inc` -> Count: 1.
  await pressKey(cdp, { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
  await waitForCondition(
    cdp,
    "Kitchen Sink TV Enter incremented Count to 1",
    () => (document.getElementById("app")?.innerText || "").includes("Count: 1")
  );

  // Spatial nav right across counter shelf -> dec -> reset, then down onto the nearest enabled
  // control below. Overview places the skin presets between the counter and the buttons matrix,
  // so Down leaves the counter shelf without jumping those intervening cards.
  await pressKey(cdp, { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
  assert((await activeTid()) === "ks-counter-dec", `Expected ks-counter-dec, got ${await activeTid()}`);
  await pressKey(cdp, { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
  assert((await activeTid()) === "ks-counter-reset", `Expected ks-counter-reset, got ${await activeTid()}`);
  const resetBottom = await evalJs(
    cdp,
    `document.querySelector('[data-testid="ks-counter-reset"]').getBoundingClientRect().bottom`
  );
  await pressKey(cdp, { key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40 });
  const belowCounter = await evalJs(
    cdp,
    `({
      tag: document.activeElement?.tagName || "",
      nvId: document.activeElement?.getAttribute("data-nv-id") || "",
      tid: document.activeElement?.getAttribute("data-testid") || document.activeElement?.id || "",
      text: (document.activeElement?.textContent || "").trim(),
      disabled: Boolean(document.activeElement?.matches?.(":disabled")),
      inCounterShelf: Boolean(document.activeElement?.closest('[data-nv-focus-group="ks-counter-shelf"]')),
      top: document.activeElement?.getBoundingClientRect().top ?? 0,
    })`
  );
  assert(
    !belowCounter.inCounterShelf &&
      belowCounter.tag === "BUTTON" &&
      belowCounter.nvId.length > 0 &&
      belowCounter.text.length > 0 &&
      !belowCounter.disabled &&
      belowCounter.tid !== "ks-counter-reset" &&
      belowCounter.tid !== "ks-btn-disabled" &&
      belowCounter.top >= resetBottom - 1,
    `Expected downward move from counter shelf onto an enabled control below it, got ${JSON.stringify(belowCounter)}`
  );

  // Move left from counter-inc back into `ks-sidebar` -> remembers `ks-nav-overview`!
  await evalJs(cdp, `document.getElementById("ks-counter-inc").focus()`);
  await pressKey(cdp, { key: "ArrowLeft", code: "ArrowLeft", windowsVirtualKeyCode: 37 });
  assert((await activeTid()) === "ks-nav-overview", `Expected sidebar group memory ks-nav-overview, got ${await activeTid()}`);

  // ArrowDown inside sidebar follows Foundations then Structure: Style v2, Forms, Selection, Overlays.
  await pressKey(cdp, { key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40 });
  assert((await activeTid()) === "ks-nav-style-v2", `Expected ks-nav-style-v2, got ${await activeTid()}`);
  await pressKey(cdp, { key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40 });
  assert((await activeTid()) === "ks-nav-forms", `Expected ks-nav-forms, got ${await activeTid()}`);
  await pressKey(cdp, { key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40 });
  assert((await activeTid()) === "ks-nav-selection", `Expected ks-nav-selection, got ${await activeTid()}`);
  await pressKey(cdp, { key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40 });
  assert((await activeTid()) === "ks-nav-overlays", `Expected ks-nav-overlays, got ${await activeTid()}`);
  await pressKey(cdp, { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
  await waitForCondition(
    cdp,
    "Overlays section opened via D-Pad sidebar + Enter",
    () => Boolean(document.querySelector('[data-testid="section-overlays"]'))
  );

  // Keyboard Escape in TV mode defers to native CloseWatcher for both Modal Dialog and Popover
  // without popping Overlays back to Overview.
  await clickElement(cdp, `document.querySelector('[data-testid="ks-open-dialog"]')`, "Open Dialog for TV Escape");
  await waitForCondition(
    cdp,
    "Dialog open for TV keyboard Escape check",
    () => Boolean(document.querySelector('[data-testid="ks-dialog"]')?.matches(":modal"))
  );
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(
    cdp,
    "TV keyboard Escape dismissed modal Dialog natively",
    () => !document.querySelector('[data-testid="ks-dialog"]')
  );
  assert(
    await evalJs(cdp, `Boolean(document.querySelector('[data-testid="section-overlays"]'))`),
    "Keyboard Escape dismissing modal Dialog must NOT pop Overlays section"
  );
  await clickElement(cdp, `document.querySelector('[data-testid="ks-popover-trigger"]')`, "Open Popover for TV Escape");
  await waitForCondition(
    cdp,
    "Popover open for TV keyboard Escape check",
    () => Boolean(document.querySelector('[data-testid="ks-popover-content"]')?.matches(":popover-open"))
  );
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(
    cdp,
    "TV keyboard Escape dismissed Popover natively",
    () => !document.querySelector('[data-testid="ks-popover-content"]')?.matches(":popover-open")
  );
  assert(
    await evalJs(cdp, `Boolean(document.querySelector('[data-testid="section-overlays"]'))`),
    "Keyboard Escape dismissing Popover must NOT pop Overlays section"
  );

  // Text input safety: typing + ArrowLeft/Right stay inside `ks-search-input`; Escape blurs without popping section!
  await typeIntoInput(cdp, `document.querySelector('[data-testid="ks-search-input"]')`, "dialog", "TV search input");
  await pressKey(cdp, { key: "ArrowLeft", code: "ArrowLeft", windowsVirtualKeyCode: 37 });
  assert((await activeTid()) === "ks-search-input", "ArrowLeft must stay inside single-line search input");
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  assert((await activeTid()) !== "ks-search-input", "Escape inside text input must blur the input");
  assert(
    await evalJs(cdp, `Boolean(document.querySelector('[data-testid="section-overlays"]'))`),
    "First Escape inside text input must NOT pop section"
  );
  // Clear search filter and return to Overview via Escape.
  await evalJs(cdp, `document.querySelector('[data-testid="ks-search-clear"]')?.click()`);
  await waitForCondition(
    cdp,
    "Search filter cleared",
    () => !document.querySelector('[data-testid="ks-search-banner"]')
  );
  await pressKey(cdp, { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await waitForCondition(
    cdp,
    "Second Escape popped Overlays back to Overview",
    () => Boolean(document.querySelector('[data-testid="section-overview"]'))
  );
  // Desktop root Escape at Overview must PassThrough (not prevented) when no overlay/route remains.
  const desktopRootEsc = await sendTvRemoteKey(cdp, evalJs, { key: "Escape", code: "Escape", keyCode: 27 });
  assert(
    !desktopRootEsc.prevented,
    `Desktop root Escape at Overview must not be swallowed: ${JSON.stringify(desktopRootEsc)}`
  );

  // Live topbar toggle OFF -> releases WebTvController cleanly (zero Rc leak) and stops intercepting ArrowRight.
  await clickElement(cdp, `document.getElementById("nv-tv-toggle")`, "Toggle TV D-Pad OFF");
  await waitForCondition(
    cdp,
    "TV mode disabled and controller freed",
    () =>
      window.__nvController.tv_mode_enabled() === false &&
      window.__nvController.tv_controller_released() === true &&
      document.getElementById("nv-tv-toggle")?.dataset.active === "false"
  );
  await evalJs(cdp, `document.getElementById("ks-nav-overview").focus()`);
  await pressKey(cdp, { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
  assert(
    (await activeTid()) === "ks-nav-overview",
    "With TV mode OFF, ArrowRight must NOT hijack desktop focus"
  );

  // Toggle TV D-Pad back ON for live Gamepad E2E!
  await clickElement(cdp, `document.getElementById("nv-tv-toggle")`, "Toggle TV D-Pad ON");
  await waitForCondition(
    cdp,
    "TV mode re-enabled via live toggle",
    () => window.__nvController.tv_mode_enabled() === true
  );
  console.log("    PASS Kitchen Sink TV Dogfood (?tv=1, shelves, next-right, Enter, text-input blur, live toggle + 0-leak uninstall)");

  // =========================================================================
  // B. Live Gamepad E2E in Chrome CDP (mock Standard Gamepad `getGamepads()`)
  // =========================================================================
  await installMockGamepadHarness(cdp, evalJs);
  try {
    await evalJs(cdp, `window.__mockGamepad.connect()`);
    await nextFrames(cdp, evalJs, 2);

    const pulseGamepadButton = async (btn, desc, cond) => {
      await evalJs(cdp, `window.__mockGamepad.setButton(${btn}, true)`);
      await waitForCondition(cdp, desc, cond);
      await evalJs(cdp, `window.__mockGamepad.setButton(${btn}, false)`);
      await nextFrames(cdp, evalJs, 2);
    };

    // 1. D-Pad Right (15), Left (14), Down (13), and Up (12) move DOM focus across sidebar & counter shelf.
    await evalJs(cdp, `document.getElementById("ks-nav-overview").focus()`);
    await pulseGamepadButton(
      15,
      "Gamepad D-Pad Right (btn 15) moved focus to ks-counter-inc",
      () => document.activeElement?.id === "ks-counter-inc"
    );
    await pulseGamepadButton(
      14,
      "Gamepad D-Pad Left (btn 14) returned focus to ks-nav-overview",
      () => document.activeElement?.id === "ks-nav-overview"
    );
    await pulseGamepadButton(
      13,
      "Gamepad D-Pad Down (btn 13) moved focus to ks-nav-style-v2",
      () => document.activeElement?.id === "ks-nav-style-v2"
    );
    await pulseGamepadButton(
      12,
      "Gamepad D-Pad Up (btn 12) returned focus to ks-nav-overview",
      () => document.activeElement?.id === "ks-nav-overview"
    );
    await pulseGamepadButton(
      15,
      "Gamepad D-Pad Right (btn 15) returned focus to ks-counter-inc",
      () => document.activeElement?.id === "ks-counter-inc"
    );

    // 2. Gamepad A (button 0) activates focused `#ks-counter-inc` (Count: 1 -> Count: 2).
    await pulseGamepadButton(
      0,
      "Gamepad A (btn 0) incremented Kitchen Sink counter to Count: 2",
      () => (document.getElementById("app")?.innerText || "").includes("Count: 2")
    );

    // 3. Analog left stick deadzone: small tilt 0.15 MUST NOT move focus even while rAF polls!
    const pollsBeforeDeadzone = await evalJs(cdp, `window.__mockGamepad.pollCount()`);
    await evalJs(cdp, `window.__mockGamepad.setAxes(0.15, 0.10)`);
    await sleep(160);
    const deadzoneState = await evalJs(
      cdp,
      `({ active: document.activeElement?.id || "", polls: window.__mockGamepad.pollCount() })`
    );
    assert(
      deadzoneState.polls > pollsBeforeDeadzone && deadzoneState.active === "ks-counter-inc",
      `Analog deadzone 0.15 must NOT move focus (expected ks-counter-inc): ${JSON.stringify(deadzoneState)}`
    );

    // 4. Analog strong tilt 0.85 moves immediately, AND holding it continuously triggers auto-repeat (> 400ms)!
    await evalJs(cdp, `window.__mockGamepad.setAxes(0.85, 0.0)`);
    await waitForCondition(
      cdp,
      "Analog stick 0.85 moved focus right to ks-counter-dec",
      () => document.activeElement?.getAttribute("data-testid") === "ks-counter-dec"
    );
    // Keep holding 0.85 WITHOUT releasing -> hold-repeat moves focus onward to `ks-counter-reset`!
    await waitForCondition(
      cdp,
      "Held analog stick 0.85 auto-repeated focus to ks-counter-reset",
      () => document.activeElement?.getAttribute("data-testid") === "ks-counter-reset",
      3000
    );
    // Release stick to 0.0, wait 2 frames, then tilt left -0.85 -> moves back to ks-counter-dec!
    await evalJs(cdp, `window.__mockGamepad.setAxes(0.0, 0.0)`);
    await nextFrames(cdp, evalJs, 2);
    await evalJs(cdp, `window.__mockGamepad.setAxes(-0.85, 0.0)`);
    await waitForCondition(
      cdp,
      "Analog stick -0.85 moved focus back left to ks-counter-dec",
      () => document.activeElement?.getAttribute("data-testid") === "ks-counter-dec"
    );
    await evalJs(cdp, `window.__mockGamepad.releaseAll()`);
    await nextFrames(cdp, evalJs, 2);

    // 5. Gamepad RB (button 5 -> ChannelUp) & LB (button 4 -> ChannelDown) switch Kitchen Sink sections!
    await pulseGamepadButton(5, "RB switched Overview -> Forms", () =>
      Boolean(document.querySelector('[data-testid="section-forms"]'))
    );
    await pulseGamepadButton(5, "RB switched Forms -> Selection", () =>
      Boolean(document.querySelector('[data-testid="section-selection"]'))
    );
    await pulseGamepadButton(5, "RB switched Selection -> Overlays", () =>
      Boolean(document.querySelector('[data-testid="section-overlays"]'))
    );
    await pulseGamepadButton(4, "LB switched Overlays -> Selection", () =>
      Boolean(document.querySelector('[data-testid="section-selection"]'))
    );
    await pulseGamepadButton(5, "RB returned Selection -> Overlays", () =>
      Boolean(document.querySelector('[data-testid="section-overlays"]'))
    );

    // 6. Gamepad B inside a focused text input blurs it first (closing OSK) without popping Overlays.
    await evalJs(cdp, `document.querySelector('[data-testid="ks-search-input"]')?.focus()`);
    assert(
      (await activeTid()) === "ks-search-input",
      "Expected ks-search-input focused before Gamepad B blur check"
    );
    await pulseGamepadButton(
      1,
      "Gamepad B blurred focused ks-search-input",
      () => document.activeElement?.getAttribute("data-testid") !== "ks-search-input"
    );
    assert(
      await evalJs(cdp, `Boolean(document.querySelector('[data-testid="section-overlays"]'))`),
      "Gamepad B blurring text input must NOT pop Overlays section"
    );

    // 7. Gamepad A opens Popover; Gamepad B dismisses Popover without popping Overlays.
    await evalJs(cdp, `document.querySelector('[data-testid="ks-popover-trigger"]')?.focus()`);
    await pulseGamepadButton(0, "Gamepad A opened Popover", () =>
      Boolean(document.querySelector('[data-testid="ks-popover-content"]')?.matches(":popover-open"))
    );
    await pulseGamepadButton(1, "Gamepad B dismissed Popover cleanly", () =>
      !document.querySelector('[data-testid="ks-popover-content"]')?.matches(":popover-open")
    );
    assert(
      await evalJs(cdp, `Boolean(document.querySelector('[data-testid="section-overlays"]'))`),
      "Gamepad B dismissing Popover must NOT pop Overlays section"
    );

    // 8. Gamepad A opens Modal Dialog; held D-Pad Down (13) and Up (12) are actually polled across
    //    >= 3 rAF ticks and stay trapped inside modal; Gamepad B dismisses dialog; second Gamepad B
    //    returns from Overlays to Overview!
    await evalJs(cdp, `document.getElementById("ks-open-dialog").focus()`);
    await pulseGamepadButton(0, "Gamepad A opened modal Dialog", () =>
      Boolean(document.querySelector('[data-testid="ks-dialog"]')?.matches(":modal"))
    );
    for (const [btn, label] of [
      [13, "Down (13)"],
      [12, "Up (12)"],
    ]) {
      const pollsBefore = await evalJs(cdp, `window.__mockGamepad.pollCount()`);
      await evalJs(
        cdp,
        `window.__tvTrapTargetPolls = ${pollsBefore + 3}; window.__mockGamepad.setButton(${btn}, true);`
      );
      await waitForCondition(
        cdp,
        `Gamepad D-Pad ${label} polled >= 3 frames inside modal Dialog`,
        () => window.__mockGamepad.pollCount() >= window.__tvTrapTargetPolls
      );
      const trapState = await evalJs(
        cdp,
        `(() => {
          const dlg = document.querySelector('[data-testid="ks-dialog"]');
          return {
            trapped: Boolean(dlg && dlg.contains(document.activeElement)),
            polls: window.__mockGamepad.pollCount(),
            active: document.activeElement?.getAttribute("data-testid") || document.activeElement?.id || "",
          };
        })()`
      );
      await evalJs(cdp, `window.__mockGamepad.setButton(${btn}, false)`);
      await nextFrames(cdp, evalJs, 2);
      assert(
        trapState.trapped && trapState.polls >= pollsBefore + 3,
        `Modal focus trap violated for Gamepad D-Pad ${label}: ${JSON.stringify(trapState)}`
      );
    }
    await pulseGamepadButton(1, "Gamepad B dismissed modal Dialog cleanly", () =>
      !document.querySelector('[data-testid="ks-dialog"]')
    );
    await pulseGamepadButton(1, "Gamepad B returned from Overlays to Overview", () =>
      Boolean(document.querySelector('[data-testid="section-overview"]'))
    );

    // 7. Cleanup verification: disable TV mode -> rAF stops immediately (0 polls), controller freed,
    //    and `gamepadconnected` does NOT restart polling while disabled!
    await evalJs(cdp, `window.__nvController.set_tv_mode(false)`);
    assert(
      await evalJs(cdp, `window.__nvController.tv_controller_released() === true`),
      "Expected WebTvController freed on disable"
    );
    await nextFrames(cdp, evalJs, 2);
    const pollsWhenDisabled = await evalJs(cdp, `window.__mockGamepad.pollCount()`);
    await evalJs(cdp, `window.dispatchEvent(new Event("gamepadconnected"))`);
    await sleep(160);
    const pollsAfterDisabledWait = await evalJs(cdp, `window.__mockGamepad.pollCount()`);
    assert(
      pollsAfterDisabledWait === pollsWhenDisabled,
      `Gamepad poller must stay stopped after disable: before=${pollsWhenDisabled} after=${pollsAfterDisabledWait}`
    );

    // Re-enable -> disconnect pad -> verify zero idle CPU polling when disconnected.
    await evalJs(cdp, `window.__nvController.set_tv_mode(true)`);
    await nextFrames(cdp, evalJs, 2);
    await evalJs(cdp, `window.__mockGamepad.disconnect()`);
    await nextFrames(cdp, evalJs, 2);
    const pollsDisconnected = await evalJs(cdp, `window.__mockGamepad.pollCount()`);
    await sleep(160);
    const pollsAfterDisconnectWait = await evalJs(cdp, `window.__mockGamepad.pollCount()`);
    assert(
      pollsAfterDisconnectWait === pollsDisconnected,
      `Gamepad poller must idle with 0 polls when disconnected: before=${pollsDisconnected} after=${pollsAfterDisconnectWait}`
    );
    console.log(
      "    PASS Live Gamepad E2E (D-Pad 12..15, A=0, B=1 dialog-dismiss + back, LB/RB=4/5 sections, analog 0.15 deadzone / 0.85 tilt + hold-repeat, 0-poll cleanup)"
    );
  } finally {
    await evalJs(cdp, `window.__mockGamepad?.restore?.()`);
  }

  await runTvRemoteKeySuite({ cdp, baseUrl, evalJs, waitForCondition, clickElement });
}
