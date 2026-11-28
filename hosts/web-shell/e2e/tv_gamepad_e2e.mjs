/**
 * Live Chrome CDP E2E suite for:
 *   A. Kitchen Sink TV D-Pad Dogfood (`?tv=1` + live `#nve-tv-toggle`, real `data-nve-focus-group`
 *      shelves, `data-nve-next-right` directional hints, text-input safety, zero-leak uninstall)
 *   B. Live Gamepad E2E via injected Standard Gamepad `navigator.getGamepads()` harness
 *      (D-Pad 12..15, A=0, B=1, LB/RB=4/5, left stick axes 0/1 deadzone + strong tilt + hold-repeat,
 *      modal dialog trapping + B dismissal, and zero polling / zero leaks after disable & disconnect)
 *   C. Live Samsung Tizen (`10009`, `10182`, `10252`, `415`, `19`, `413`, `412`, `417`, `403..406`,
 *      `427`/`428`, `457` + `registerKeyBatch` + `exit()`) & LG webOS (`461`, `33`/`34`, media,
 *      colors, `457` + `platformBack()`) key-code validation via real CDP UA emulation.
 */

const TIZEN_UA =
  "Mozilla/5.0 (SMART-TV; LINUX; Tizen 6.5) AppleWebKit/537.36 (KHTML, like Gecko) 76.0.3809.146/6.5 TV Safari/537.36";
const WEBOS_UA =
  "Mozilla/5.0 (Web0S; Linux/SmartTV) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/79.0.3945.79 Safari/537.36 WebAppManager";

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

/**
 * Dispatches one cancelable synthetic `KeyboardEvent("keydown")` directly on the active element
 * (or `document.body`) and asserts `keyCode` was preserved intact. Uses `Object.defineProperty`
 * when needed so extended CE-HTML/Tizen/webOS keyCodes (> 255, e.g. 403..461, 10009, 10182, 10252)
 * reach the key interceptor without Chromium's `windowsVirtualKeyCode` clamping.
 */
async function sendTvRemoteKey(cdp, evalJs, { key = "Unidentified", code = "", keyCode }) {
  return evalJs(
    cdp,
    `(() => {
      const target = document.activeElement && document.activeElement !== document.body
        ? document.activeElement
        : document.body;
      const ev = new KeyboardEvent("keydown", {
        key: ${JSON.stringify(key)},
        code: ${JSON.stringify(code)},
        keyCode: ${keyCode},
        which: ${keyCode},
        bubbles: true,
        cancelable: true,
      });
      // Ensure Chromium exposes the exact extended TV keyCode (> 255) on the event object.
      if (ev.keyCode !== ${keyCode}) {
        Object.defineProperty(ev, "keyCode", { get: () => ${keyCode} });
      }
      target.dispatchEvent(ev);
      return {
        key: ev.key,
        keyCode: ev.keyCode,
        prevented: ev.defaultPrevented,
        activeTestId: document.activeElement?.getAttribute("data-testid") || document.activeElement?.id || "",
      };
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
      window.__nveController?.app_name === "KitchenSinkApp" &&
      window.__nveController?.tv_mode_enabled?.() === true &&
      document.getElementById("app")?.getAttribute("data-nve-tv-mode") === "1" &&
      document.getElementById("nve-tv-toggle")?.dataset.active === "true"
  );

  // Verify real NVE HtmlDataAttrs rendered shelves & directional hints into the DOM.
  const domHints = await evalJs(
    cdp,
    `({
      toolbar: Boolean(document.querySelector('[data-testid="ks-toolbar"][data-nve-focus-group="ks-toolbar"]')),
      sidebar: Boolean(document.querySelector('[data-testid="ks-desktop-sidebar"][data-nve-focus-group="ks-sidebar"]')),
      counterShelf: Boolean(document.querySelector('[data-nve-focus-group="ks-counter-shelf"]')),
      buttonsShelf: Boolean(document.querySelector('[data-nve-focus-group="ks-buttons-shelf"]')),
      nextRight: document.getElementById("ks-nav-overview")?.getAttribute("data-nve-next-right") || "",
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

  // Focus sidebar Overview item -> trusted CDP ArrowRight follows `data-nve-next-right` to `#ks-counter-inc`.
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

  // Spatial nav right across counter shelf -> dec -> reset, then down into buttons shelf, then left back to sidebar.
  await pressKey(cdp, { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
  assert((await activeTid()) === "ks-counter-dec", `Expected ks-counter-dec, got ${await activeTid()}`);
  await pressKey(cdp, { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
  assert((await activeTid()) === "ks-counter-reset", `Expected ks-counter-reset, got ${await activeTid()}`);
  await pressKey(cdp, { key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40 });
  const belowCounter = await evalJs(
    cdp,
    `({
      tag: document.activeElement?.tagName || "",
      nveId: document.activeElement?.getAttribute("data-nve-id") || "",
      tid: document.activeElement?.getAttribute("data-testid") || document.activeElement?.id || "",
      text: (document.activeElement?.textContent || "").trim(),
      disabled: Boolean(document.activeElement?.matches?.(":disabled")),
      inButtonsShelf: Boolean(document.activeElement?.closest('[data-nve-focus-group="ks-buttons-shelf"]')),
    })`
  );
  assert(
    belowCounter.inButtonsShelf &&
      belowCounter.tag === "BUTTON" &&
      belowCounter.nveId.length > 0 &&
      belowCounter.text.length > 0 &&
      !belowCounter.disabled &&
      belowCounter.tid !== "ks-counter-reset" &&
      belowCounter.tid !== "ks-btn-disabled",
    `Expected downward move from counter shelf into an enabled button in ks-buttons-shelf, got ${JSON.stringify(belowCounter)}`
  );

  // Move left from counter-inc back into `ks-sidebar` -> remembers `ks-nav-overview`!
  await evalJs(cdp, `document.getElementById("ks-counter-inc").focus()`);
  await pressKey(cdp, { key: "ArrowLeft", code: "ArrowLeft", windowsVirtualKeyCode: 37 });
  assert((await activeTid()) === "ks-nav-overview", `Expected sidebar group memory ks-nav-overview, got ${await activeTid()}`);

  // ArrowDown inside sidebar moves to Forms, Selection, Overlays -> Enter activates Overlays!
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
  await clickElement(cdp, `document.getElementById("nve-tv-toggle")`, "Toggle TV D-Pad OFF");
  await waitForCondition(
    cdp,
    "TV mode disabled and controller freed",
    () =>
      window.__nveController.tv_mode_enabled() === false &&
      window.__nveController.tv_controller_released() === true &&
      document.getElementById("nve-tv-toggle")?.dataset.active === "false"
  );
  await evalJs(cdp, `document.getElementById("ks-nav-overview").focus()`);
  await pressKey(cdp, { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
  assert(
    (await activeTid()) === "ks-nav-overview",
    "With TV mode OFF, ArrowRight must NOT hijack desktop focus"
  );

  // Toggle TV D-Pad back ON for live Gamepad E2E!
  await clickElement(cdp, `document.getElementById("nve-tv-toggle")`, "Toggle TV D-Pad ON");
  await waitForCondition(
    cdp,
    "TV mode re-enabled via live toggle",
    () => window.__nveController.tv_mode_enabled() === true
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
      "Gamepad D-Pad Down (btn 13) moved focus to ks-nav-forms",
      () => document.activeElement?.id === "ks-nav-forms"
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
    await evalJs(cdp, `window.__nveController.set_tv_mode(false)`);
    assert(
      await evalJs(cdp, `window.__nveController.tv_controller_released() === true`),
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
    await evalJs(cdp, `window.__nveController.set_tv_mode(true)`);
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

  // =========================================================================
  // C. Live Chrome CDP Samsung Tizen & LG webOS Key-Code Validation
  // =========================================================================
  let bootScriptId = null;
  try {
    // --- C1. Samsung Tizen 6.5 ---
    await cdp.send("Emulation.setUserAgentOverride", { userAgent: TIZEN_UA });
    const tizenBoot = await cdp.send("Page.addScriptToEvaluateOnNewDocument", {
      source: `(() => {
        window.__tizenRegisteredKeys = [];
        window.__tizenExitCalls = 0;
        const supported = [
          "Exit", "MediaPlayPause", "MediaPlay", "MediaPause", "MediaStop",
          "MediaFastForward", "MediaRewind", "MediaTrackNext", "MediaTrackPrevious",
          "ChannelUp", "ChannelDown", "ColorF0Red", "ColorF1Green", "ColorF2Yellow",
          "ColorF3Blue", "Info", "Guide", "Tools",
          "0","1","2","3","4","5","6","7","8","9"
        ].map((name) => ({ name }));
        window.tizen = {
          tvinputdevice: {
            getSupportedKeys: () => supported,
            registerKeyBatch: (names) => { window.__tizenRegisteredKeys = Array.from(names); },
          },
          application: {
            getCurrentApplication: () => ({
              exit: () => { window.__tizenExitCalls += 1; },
            }),
          },
        };
      })();`,
    });
    bootScriptId = tizenBoot.identifier;

    await cdp.send("Page.navigate", { url: `${baseUrl}/?app=kitchen-sink&ws=off&reset=1` });
    await waitForCondition(
      cdp,
      "Kitchen Sink auto-detected Tizen platform and registered keys",
      () =>
        window.__nveController?.app_name === "KitchenSinkApp" &&
        window.__nveController?.tv_mode_enabled?.() === true &&
        window.__nveController?.tv_platform?.() === "Tizen" &&
        (window.__tizenRegisteredKeys?.length || 0) === 28
    );
    await evalJs(cdp, `window.__nveController.tv_clear_action_log()`);

    // Dispatch all Tizen remote legacy keyCodes (`key: "Unidentified"`) and verify real effects + log.
    const tizenMediaAndInfo = [
      [415, "Play"],
      [19, "Pause"],
      [10252, "PlayPause"],
      [413, "Stop"],
      [412, "Rewind"],
      [417, "FastForward"],
      [457, "Info"],
    ];
    for (const [keyCode, expectedName] of tizenMediaAndInfo) {
      const res = await sendTvRemoteKey(cdp, evalJs, { key: "Unidentified", keyCode });
      const last = await evalJs(cdp, `window.__nveController.tv_last_action()`);
      assert(
        res.prevented && last === expectedName,
        `Tizen keyCode ${keyCode} expected ${expectedName} (prevented=true), got last=${last} res=${JSON.stringify(res)}`
      );
    }

    // Color keys 403..406 drive real Kitchen Sink controls!
    for (const [keyCode, expectedName] of [
      [403, "ColorRed"],
      [404, "ColorGreen"],
      [405, "ColorYellow"],
      [406, "ColorBlue"],
    ]) {
      const res = await sendTvRemoteKey(cdp, evalJs, { key: "Unidentified", keyCode });
      const last = await evalJs(cdp, `window.__nveController.tv_last_action()`);
      assert(res.prevented && last === expectedName, `Tizen color ${keyCode}: got ${last}`);
    }
    await waitForCondition(
      cdp,
      "Tizen color keys updated Kitchen Sink Theme/Density/Locale/ReducedMotion",
      () => {
        const txt = document.getElementById("app")?.innerText || "";
        return (
          txt.includes("Theme: Light") &&
          txt.includes("Locale: de-DE") &&
          txt.includes("Reduced Motion: ON")
        );
      }
    );

    // ChannelUp (427) / ChannelDown (428) switch sections.
    await sendTvRemoteKey(cdp, evalJs, { key: "Unidentified", keyCode: 427 });
    await waitForCondition(cdp, "Tizen 427 ChannelUp -> Forms", () =>
      Boolean(document.querySelector('[data-testid="section-forms"]'))
    );
    await sendTvRemoteKey(cdp, evalJs, { key: "Unidentified", keyCode: 428 });
    await waitForCondition(cdp, "Tizen 428 ChannelDown -> Overview", () =>
      Boolean(document.querySelector('[data-testid="section-overview"]'))
    );

    // Navigate to Overlays, dismiss Popover via Tizen 10009, open modal dialog, dismiss via 10009,
    // then pop Overlays back to Overview via second `10009`!
    await clickElement(cdp, `document.querySelector('[data-testid="ks-nav-overlays"]')`, "Nav Overlays for Tizen 10009");
    await waitForCondition(cdp, "Overlays mounted", () => Boolean(document.querySelector('[data-testid="section-overlays"]')));
    await clickElement(cdp, `document.querySelector('[data-testid="ks-popover-trigger"]')`, "Open Popover for Tizen 10009");
    await waitForCondition(
      cdp,
      "Popover open for Tizen 10009",
      () => Boolean(document.querySelector('[data-testid="ks-popover-content"]')?.matches(":popover-open"))
    );
    const tizenBackPop = await sendTvRemoteKey(cdp, evalJs, { key: "Unidentified", keyCode: 10009 });
    assert(tizenBackPop.prevented, "Tizen 10009 Back must preventDefault when dismissing popover");
    await waitForCondition(
      cdp,
      "Tizen 10009 closed Popover",
      () => !document.querySelector('[data-testid="ks-popover-content"]')?.matches(":popover-open")
    );
    assert(
      await evalJs(cdp, `Boolean(document.querySelector('[data-testid="section-overlays"]'))`),
      "Tizen 10009 dismissing Popover must NOT pop Overlays section"
    );
    await clickElement(cdp, `document.querySelector('[data-testid="ks-open-dialog"]')`, "Open Dialog for Tizen 10009");
    await waitForCondition(cdp, "Dialog open", () => Boolean(document.querySelector('[data-testid="ks-dialog"]')?.matches(":modal")));
    const tizenBackDlg = await sendTvRemoteKey(cdp, evalJs, { key: "Unidentified", keyCode: 10009 });
    assert(tizenBackDlg.prevented, "Tizen 10009 Back must preventDefault when dismissing dialog");
    await waitForCondition(cdp, "Tizen 10009 closed modal Dialog", () => !document.querySelector('[data-testid="ks-dialog"]'));
    const tizenBackSec = await sendTvRemoteKey(cdp, evalJs, { key: "Unidentified", keyCode: 10009 });
    assert(tizenBackSec.prevented, "Tizen 10009 Back must pop section");
    await waitForCondition(cdp, "Tizen 10009 popped Overlays -> Overview", () =>
      Boolean(document.querySelector('[data-testid="section-overview"]'))
    );

    // Tizen 10182 Exit triggers `tizen.application.getCurrentApplication().exit()`.
    const tizenExit = await sendTvRemoteKey(cdp, evalJs, { key: "Unidentified", keyCode: 10182 });
    const exitCalls = await evalJs(cdp, `window.__tizenExitCalls`);
    const lastExit = await evalJs(cdp, `window.__nveController.tv_last_action()`);
    assert(
      tizenExit.prevented && lastExit === "Exit" && exitCalls === 1,
      `Tizen 10182 Exit failed: last=${lastExit} exitCalls=${exitCalls} res=${JSON.stringify(tizenExit)}`
    );

    await cdp.send("Page.removeScriptToEvaluateOnNewDocument", { identifier: bootScriptId });
    bootScriptId = null;

    // --- C2. LG webOS ---
    await cdp.send("Emulation.setUserAgentOverride", { userAgent: WEBOS_UA });
    const webosBoot = await cdp.send("Page.addScriptToEvaluateOnNewDocument", {
      source: `(() => {
        window.__webOsBackCalls = 0;
        window.webOS = {
          platformBack: () => { window.__webOsBackCalls += 1; },
        };
      })();`,
    });
    bootScriptId = webosBoot.identifier;

    await cdp.send("Page.navigate", { url: `${baseUrl}/?app=kitchen-sink&ws=off&reset=1` });
    await waitForCondition(
      cdp,
      "Kitchen Sink auto-detected WebOs platform",
      () =>
        window.__nveController?.app_name === "KitchenSinkApp" &&
        window.__nveController?.tv_mode_enabled?.() === true &&
        window.__nveController?.tv_platform?.() === "WebOs"
    );
    await evalJs(cdp, `window.__nveController.tv_clear_action_log()`);

    // webOS ChannelUp (33 / PageUp) & ChannelDown (34 / PageDown).
    const chUp = await sendTvRemoteKey(cdp, evalJs, { key: "PageUp", code: "PageUp", keyCode: 33 });
    assert(chUp.prevented, "webOS PageUp/33 must map to ChannelUp");
    await waitForCondition(cdp, "webOS 33 ChannelUp -> Forms", () =>
      Boolean(document.querySelector('[data-testid="section-forms"]'))
    );
    const chDown = await sendTvRemoteKey(cdp, evalJs, { key: "PageDown", code: "PageDown", keyCode: 34 });
    assert(chDown.prevented, "webOS PageDown/34 must map to ChannelDown");
    await waitForCondition(cdp, "webOS 34 ChannelDown -> Overview", () =>
      Boolean(document.querySelector('[data-testid="section-overview"]'))
    );

    // webOS media (415, 19, 413, 412, 417), color (403..406), and info (457) codes.
    for (const [keyCode, expectedName] of [
      [415, "Play"],
      [19, "Pause"],
      [413, "Stop"],
      [412, "Rewind"],
      [417, "FastForward"],
      [403, "ColorRed"],
      [404, "ColorGreen"],
      [405, "ColorYellow"],
      [406, "ColorBlue"],
      [457, "Info"],
    ]) {
      const res = await sendTvRemoteKey(cdp, evalJs, { key: "Unidentified", keyCode });
      const last = await evalJs(cdp, `window.__nveController.tv_last_action()`);
      assert(
        res.prevented && last === expectedName,
        `webOS keyCode ${keyCode} expected ${expectedName}, got ${last}`
      );
    }

    // webOS 461 Back: dismisses modal dialog -> pops Overlays to Overview -> invokes webOS.platformBack() on root!
    await clickElement(cdp, `document.querySelector('[data-testid="ks-nav-overlays"]')`, "Nav Overlays for webOS 461");
    await waitForCondition(cdp, "Overlays mounted", () => Boolean(document.querySelector('[data-testid="section-overlays"]')));
    await clickElement(cdp, `document.querySelector('[data-testid="ks-open-dialog"]')`, "Open Dialog for webOS 461");
    await waitForCondition(cdp, "Dialog open", () => Boolean(document.querySelector('[data-testid="ks-dialog"]')?.matches(":modal")));
    const webosBackDlg = await sendTvRemoteKey(cdp, evalJs, { key: "Unidentified", keyCode: 461 });
    assert(webosBackDlg.prevented, "webOS 461 Back must dismiss modal Dialog");
    await waitForCondition(cdp, "webOS 461 closed modal Dialog", () => !document.querySelector('[data-testid="ks-dialog"]'));
    await sendTvRemoteKey(cdp, evalJs, { key: "Unidentified", keyCode: 461 });
    await waitForCondition(cdp, "webOS 461 popped Overlays -> Overview", () =>
      Boolean(document.querySelector('[data-testid="section-overview"]'))
    );
    await sendTvRemoteKey(cdp, evalJs, { key: "Unidentified", keyCode: 461 });
    const webosBackCalls = await evalJs(cdp, `window.__webOsBackCalls`);
    assert(webosBackCalls === 1, `webOS 461 on root Overview expected platformBack() once, got ${webosBackCalls}`);

    console.log(
      "    PASS Live Tizen (10009/10182/10252/415/19/413/412/417/403..406/427/428/457 + registerKeyBatch + exit) & webOS (461/33/34/media/colors/457 + platformBack) E2E"
    );
  } finally {
    if (bootScriptId) {
      await cdp
        .send("Page.removeScriptToEvaluateOnNewDocument", { identifier: bootScriptId })
        .catch(() => {});
    }
    await cdp.send("Emulation.setUserAgentOverride", { userAgent: "" }).catch(() => {});
  }
}
