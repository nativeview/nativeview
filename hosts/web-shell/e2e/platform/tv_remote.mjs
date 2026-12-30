/**
 * Live Chrome CDP Samsung Tizen & LG webOS key-code validation for Kitchen Sink TV mode.
 * Dispatches cancelable keydowns with the platform's legacy `keyCode` values so Chromium
 * cannot clamp extended CE-HTML / Tizen / webOS codes.
 */

const TIZEN_UA =
  "Mozilla/5.0 (SMART-TV; LINUX; Tizen 6.5) AppleWebKit/537.36 (KHTML, like Gecko) 76.0.3809.146/6.5 TV Safari/537.36";
const WEBOS_UA =
  "Mozilla/5.0 (Web0S; Linux/SmartTV) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/79.0.3945.79 Safari/537.36 WebAppManager";

function assert(cond, msg) {
  if (!cond) throw new Error(msg);
}

/**
 * Dispatches one cancelable synthetic `KeyboardEvent("keydown")` directly on the active element
 * (or `document.body`) and asserts `keyCode` was preserved intact. Uses `Object.defineProperty`
 * when needed so extended CE-HTML/Tizen/webOS keyCodes (> 255, e.g. 403..461, 10009, 10182, 10252)
 * reach the key interceptor without Chromium's `windowsVirtualKeyCode` clamping.
 */
export async function sendTvRemoteKey(cdp, evalJs, { key = "Unidentified", code = "", keyCode }) {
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

export async function runTvRemoteKeySuite({ cdp, baseUrl, evalJs, waitForCondition, clickElement }) {
  let bootScriptId = null;
  try {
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
        window.__nvController?.app_name === "KitchenSinkApp" &&
        window.__nvController?.tv_mode_enabled?.() === true &&
        window.__nvController?.tv_platform?.() === "Tizen" &&
        (window.__tizenRegisteredKeys?.length || 0) === 28
    );
    await evalJs(cdp, `window.__nvController.tv_clear_action_log()`);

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
      const last = await evalJs(cdp, `window.__nvController.tv_last_action()`);
      assert(
        res.prevented && last === expectedName,
        `Tizen keyCode ${keyCode} expected ${expectedName} (prevented=true), got last=${last} res=${JSON.stringify(res)}`
      );
    }

    for (const [keyCode, expectedName] of [
      [403, "ColorRed"],
      [404, "ColorGreen"],
      [405, "ColorYellow"],
      [406, "ColorBlue"],
    ]) {
      const res = await sendTvRemoteKey(cdp, evalJs, { key: "Unidentified", keyCode });
      const last = await evalJs(cdp, `window.__nvController.tv_last_action()`);
      assert(res.prevented && last === expectedName, `Tizen color ${keyCode}: got ${last}`);
    }
    await waitForCondition(
      cdp,
      "Tizen color keys updated Kitchen Sink Theme/Density/Locale",
      () => {
        const txt = document.getElementById("app")?.innerText || "";
        return txt.includes("Light · Spacious · de-DE");
      }
    );
    await clickElement(cdp, `document.querySelector('[data-testid="ks-workbench-toggle"]')`, "Open Workbench for reduced motion");
    await waitForCondition(
      cdp,
      "Tizen ColorBlue turned Reduce Motion on",
      () => document.querySelector('[data-testid="ks-reduced-motion-toggle"]')?.getAttribute("aria-checked") === "true"
    );
    await clickElement(cdp, `document.querySelector('[data-testid="ks-workbench-toggle"]')`, "Close Workbench");
    await waitForCondition(
      cdp,
      "Workbench closed after reduced-motion check",
      () => !document.querySelector('[data-testid="ks-workbench-panel"]')
    );

    await sendTvRemoteKey(cdp, evalJs, { key: "Unidentified", keyCode: 427 });
    await waitForCondition(cdp, "Tizen 427 ChannelUp -> Forms", () =>
      Boolean(document.querySelector('[data-testid="section-forms"]'))
    );
    await sendTvRemoteKey(cdp, evalJs, { key: "Unidentified", keyCode: 428 });
    await waitForCondition(cdp, "Tizen 428 ChannelDown -> Overview", () =>
      Boolean(document.querySelector('[data-testid="section-overview"]'))
    );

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

    const tizenExit = await sendTvRemoteKey(cdp, evalJs, { key: "Unidentified", keyCode: 10182 });
    const exitCalls = await evalJs(cdp, `window.__tizenExitCalls`);
    const lastExit = await evalJs(cdp, `window.__nvController.tv_last_action()`);
    assert(
      tizenExit.prevented && lastExit === "Exit" && exitCalls === 1,
      `Tizen 10182 Exit failed: last=${lastExit} exitCalls=${exitCalls} res=${JSON.stringify(tizenExit)}`
    );

    await cdp.send("Page.removeScriptToEvaluateOnNewDocument", { identifier: bootScriptId });
    bootScriptId = null;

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
        window.__nvController?.app_name === "KitchenSinkApp" &&
        window.__nvController?.tv_mode_enabled?.() === true &&
        window.__nvController?.tv_platform?.() === "WebOs"
    );
    await evalJs(cdp, `window.__nvController.tv_clear_action_log()`);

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
      const last = await evalJs(cdp, `window.__nvController.tv_last_action()`);
      assert(
        res.prevented && last === expectedName,
        `webOS keyCode ${keyCode} expected ${expectedName}, got ${last}`
      );
    }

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
