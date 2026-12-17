import { capturePng, findByTestId, setViewport } from "./helpers.mjs";

/**
 * Soft keyboard tiers on a touch-emulated phone (393x852): the VirtualKeyboard overlay Chromium
 * uses by default (exact `geometrychange` rect, `KeyboardAvoidingView` pads, the focused composer
 * is scrolled above the keyboard), `resize` mode (`overlaysContent` off, the layout viewport
 * shrinks, `os_resize=true`, nothing padded twice), and the iOS Safari keyboard pan (visual
 * viewport panned by `offsetTop`, reported as an overlay and scrolled back).
 *
 * Desktop Chrome shows no soft keyboard, so the keyboard's signals are produced the way the
 * browser produces them: a `navigator.virtualKeyboard.boundingRect` + `geometrychange`, a device
 * metrics override shrinking the layout viewport, and `visualViewport` geometry + `scroll`.
 */
export async function runSoftKeyboardSuite({ cdp, evalJs, waitForCondition, clickElement, qaDir }) {
  // `WebCaps` are probed once per document: enable touch, then reload so `Touch` is detected.
  await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await setViewport(cdp, 393, 852, true);
  await cdp.send("Page.reload", { ignoreCache: false });
  await waitForCondition(cdp, "Kitchen sink remounted with touch", () => window.__nvController?.app_name === "KitchenSinkApp");
  await clickElement(cdp, findByTestId("ks-mobile-tab-layout"), "Mobile nav Layout");
  await waitForCondition(cdp, "Layout section mounted", () => Boolean(document.querySelector('[data-testid="ks-chat-composer"]')));

  const readout = () => evalJs(cdp, `document.querySelector('[data-testid="ks-kb-live-readout"]')?.textContent || ''`);
  const expectReadout = async (label, kb, osResize, effective) => {
    const needle = `KB: ${kb}dp (os_resize=${osResize}`;
    await waitForCondition(cdp, `${label}: ${needle}`, `() => (document.querySelector('[data-testid="ks-kb-live-readout"]')?.textContent || '').includes(${JSON.stringify(needle)})`);
    const text = await readout();
    if (!text.includes(`Effective bottom: ${effective}dp`)) {
      throw new Error(`${label}: expected effective bottom ${effective}dp, readout: ${text}`);
    }
  };
  const composer = `(() => { const el = document.querySelector('[data-testid="ks-chat-composer"]'); return el?.matches('input,textarea') ? el : el?.querySelector('input,textarea'); })()`;
  const composerBottom = () => evalJs(cdp, `${composer}.getBoundingClientRect().bottom`);
  const fakeRect = (rect) =>
    evalJs(
      cdp,
      `(() => {
        const vk = navigator.virtualKeyboard;
        const r = ${rect ? `new DOMRect(${rect.join(",")})` : "null"};
        if (r) Object.defineProperty(vk, 'boundingRect', { value: r, configurable: true });
        else delete vk.boundingRect;
        vk.dispatchEvent(new Event('geometrychange'));
        return true;
      })()`
    );

  // 1. Chromium default: VirtualKeyboard overlay.
  const tier = await evalJs(cdp, `({ tier: window.__nvController.keyboard_tier(), overlays: navigator.virtualKeyboard?.overlaysContent })`);
  if (tier.tier !== "virtual-keyboard" || tier.overlays !== true) {
    throw new Error(`Expected the VirtualKeyboard tier with overlaysContent on Chromium, got ${JSON.stringify(tier)}`);
  }
  await expectReadout("closed", 0, false, 0);
  // Park the composer near the bottom, focus it, then open a 300px keyboard over it.
  await evalJs(cdp, `${composer}.scrollIntoView({ block: 'end' }); ${composer}.focus({ preventScroll: true }); true`);
  const layoutH = await evalJs(cdp, `window.innerHeight`);
  await fakeRect([0, layoutH - 300, 393, 300]);
  await expectReadout("VirtualKeyboard overlay", 300, false, 300);
  const limit = layoutH - 300 - 8;
  const bottom = await composerBottom();
  if (bottom > limit + 1) {
    throw new Error(`Focused composer not revealed above the keyboard: bottom ${bottom} > ${limit}`);
  }
  await capturePng(cdp, qaDir, "keyboard-01-virtual-keyboard-overlay");
  // A floating keyboard (narrower than the page) covers no bottom band.
  await fakeRect([40, 200, 300, 260]);
  await expectReadout("floating keyboard", 0, false, 0);
  await fakeRect(null);
  await expectReadout("closed again", 0, false, 0);

  // 2. Resize mode: the browser shrinks the layout viewport (`interactive-widget=resizes-content`).
  const resize = await evalJs(cdp, `(() => { const ok = window.__nvController.set_keyboard_mode('resize'); return { ok, tier: window.__nvController.keyboard_tier(), overlays: navigator.virtualKeyboard?.overlaysContent }; })()`);
  if (!resize.ok || resize.tier !== "visual-viewport" || resize.overlays !== false) {
    throw new Error(`Expected resize mode on the visualViewport tier with overlaysContent off, got ${JSON.stringify(resize)}`);
  }
  await evalJs(cdp, `${composer}.focus({ preventScroll: true }); true`);
  await setViewport(cdp, 393, 516, true);
  await expectReadout("layout resize", 336, true, 0);
  const shellH = await evalJs(cdp, `document.querySelector('.shell')?.getBoundingClientRect().height ?? 0`);
  if (Math.abs(shellH - 516) > 1) {
    throw new Error(`Expected the 100dvh shell to follow the resized layout viewport (516), got ${shellH}`);
  }
  await capturePng(cdp, qaDir, "keyboard-02-resize");
  await setViewport(cdp, 393, 852, true);
  await expectReadout("resize closed", 0, false, 0);

  // 3. iOS Safari before `interactive-widget`: the visual viewport shrinks and pans.
  const fakeViewport = (height, offsetTop) =>
    evalJs(
      cdp,
      `(() => {
        const vv = window.visualViewport;
        for (const [k, v] of [['height', ${height}], ['offsetTop', ${offsetTop}]]) {
          if (v === null) delete vv[k];
          else Object.defineProperty(vv, k, { value: v, configurable: true });
        }
        vv.dispatchEvent(new Event('scroll'));
        return true;
      })()`
    );
  await evalJs(cdp, `window.scrollTo(0, 0); true`);
  await fakeViewport(852 - 330, 330);
  await expectReadout("Safari pan", 330, false, 330);
  await fakeViewport(null, null);
  await expectReadout("Safari pan closed", 0, false, 0);

  await evalJs(cdp, `window.__nvController.set_keyboard_mode('auto'); document.activeElement?.blur(); true`);
  await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: false });
  await setViewport(cdp, 1280, 840, false);
  console.log("    PASS soft keyboard tiers (VirtualKeyboard overlay + reveal, floating, resize, Safari pan)");
}
