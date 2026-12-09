/**
 * Real headless Chromium E2E for `nativeview-clipboard-web` (generated `export_clipboard_web_host!`
 * binding over `web/js/host.js`, ADR-018): verifies that a pending `read_text_async` across surface
 * unmount cancels cleanly (`hybrid_web_pending` returns to 0) and that a late-settling browser
 * `navigator.clipboard.readText()` Promise after unmount neither panics nor delivers a stale result.
 */

const SURFACE = 98;

export async function runClipboardWebSuite({ cdp, evalJs, waitForCondition }) {
  console.log("  [Clipboard] pending read_text_async across surface unmount");
  await waitForCondition(
    cdp,
    "clipboard probe export",
    () =>
      typeof window.__nvWasmMod?.host_services_clipboard === "function" &&
      typeof window.__nvWasmMod?.host_services_slab_counts === "function"
  );
  const r = await evalJs(
    cdp,
    `(async () => {
      const mod = window.__nvWasmMod;
      const tick = () => new Promise((res) => setTimeout(res, 0));
      mod.host_services_clipboard(${SURFACE}, 'take_log');
      const baseline = Array.from(mod.host_services_slab_counts());

      const desc = Object.getOwnPropertyDescriptor(navigator, 'clipboard');
      let resolveRead = null;
      Object.defineProperty(navigator, 'clipboard', {
        value: {
          readText: () => new Promise((res) => { resolveRead = res; }),
          writeText: async () => {},
        },
        configurable: true,
      });

      const el = document.createElement('div');
      el.id = 'nv-clipboard-unmount-test';
      el.style.cssText = 'position:fixed;left:-9999px;top:0;width:640px;height:480px;';
      document.body.appendChild(el);

      let reqId = null;
      let pendingBeforeUnmount = null;
      let afterUnmount = null;
      let logAfterUnmount = '';
      let afterLateResolve = null;
      let logAfterLateResolve = '';
      try {
        const ctrl = mod.start_studio_workspace_app_on_surface(${SURFACE}, 'nv-clipboard-unmount-test', null);
        reqId = mod.host_services_clipboard(${SURFACE}, 'read_async');
        pendingBeforeUnmount = Array.from(mod.host_services_slab_counts());
        // Unmount while navigator.clipboard.readText() is still pending.
        ctrl.unmount();
        ctrl.free();
        await tick();
        afterUnmount = Array.from(mod.host_services_slab_counts());
        logAfterUnmount = mod.host_services_clipboard(${SURFACE}, 'take_log');
        // Now settle the stale browser Promise after unmount.
        if (resolveRead) resolveRead('late-clipboard-text');
        await tick();
        afterLateResolve = Array.from(mod.host_services_slab_counts());
        logAfterLateResolve = mod.host_services_clipboard(${SURFACE}, 'take_log');
      } finally {
        el.remove();
        if (desc) Object.defineProperty(navigator, 'clipboard', desc);
        else delete navigator.clipboard;
      }
      return {
        baseline,
        reqId,
        pendingBeforeUnmount,
        afterUnmount,
        logAfterUnmount,
        afterLateResolve,
        logAfterLateResolve,
      };
    })()`
  );
  const expect = (cond, what) => {
    if (!cond) throw new Error(`Clipboard E2E: ${what}: ${JSON.stringify(r)}`);
  };
  expect(typeof r.reqId === "number", "pending read_text_async returns a numeric request id");
  expect(
    r.pendingBeforeUnmount[3] === r.baseline[3] + 1,
    "hybrid_web_pending increments by 1 while read_text_async is in flight"
  );
  expect(
    r.afterUnmount[3] === r.baseline[3],
    "unmount cancels the pending clipboard read and returns hybrid_web_pending to baseline"
  );
  expect(
    r.afterLateResolve[3] === r.baseline[3],
    "late-settling Promise after unmount leaves hybrid_web_pending at baseline"
  );
  expect(
    !r.logAfterLateResolve.includes("late-clipboard-text"),
    "late-settling Promise after unmount never delivers stale text"
  );
  console.log(
    `    PASS clipboard: pending read_text_async cancelled cleanly on unmount (late resolve ignored, pending=${r.afterLateResolve[3]})`
  );
}
