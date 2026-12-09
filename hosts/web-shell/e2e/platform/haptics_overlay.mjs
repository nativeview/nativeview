#!/usr/bin/env node
/**
 * Browser E2E verification for the iOS Safari `<label data-nv-decoration data-nv-haptic><input
 * type="checkbox" switch>` overlay contract (single `Press` per click, zero leaked `input`/`change`
 * events reaching `#app`, Tab focus skipping the hidden switch, `disabled` mirroring, and
 * `touch-action: inherit` scroll passthrough).
 *
 * Zero external npm dependencies (uses the repo's local Chrome CDP helper `./cdp.mjs`).
 *
 * Usage:
 *   node hosts/web-shell/e2e/haptics_overlay.mjs
 */

import http from "node:http";
import { connectFirstPage, evalJs, findChromeBinary, launchHeadlessChrome, stopChrome } from "../cdp.mjs";

const HARNESS_HTML = `<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>NV Haptics Overlay E2E</title>
<style>
  #app { display: flex; flex-direction: column; gap: 12px; padding: 16px; }
  .nv-btn { position: relative; width: 180px; height: 48px; display: flex; align-items: center; justify-content: center; border: 1px solid #888; }
</style>
</head>
<body>
  <div id="app" data-nv-root>
    <button id="before" type="button">Before</button>
    <div id="haptic-btn" class="nv-btn" role="button" tabindex="0" data-nv-id="7" style="touch-action: pan-y">
      <span>Tap Haptic</span>
      <label data-nv-decoration data-nv-haptic aria-hidden="true"
             style="position:absolute;inset:0;touch-action:inherit;-webkit-tap-highlight-color:transparent">
        <input type="checkbox" switch tabindex="-1" aria-hidden="true" data-nv-haptic-input
               style="position:absolute;width:1px;height:1px;margin:0;opacity:0;pointer-events:none;visibility:hidden">
      </label>
    </div>
    <button id="after" type="button">After</button>
  </div>
  <script>
    const nvStop = (e) => { e.stopPropagation(); };
    const input = document.querySelector('[data-nv-haptic-input]');
    input.addEventListener('click', nvStop);
    input.addEventListener('input', nvStop);
    input.addEventListener('change', nvStop);

    window.__log = { rootClicks: 0, rootInputs: 0, rootChanges: 0, switchToggles: 0 };
    const app = document.getElementById('app');
    app.addEventListener('click', (e) => {
      if (e.target.closest('[data-nv-id="7"]')) window.__log.rootClicks += 1;
    });
    app.addEventListener('input', () => { window.__log.rootInputs += 1; });
    app.addEventListener('change', () => { window.__log.rootChanges += 1; });
    input.addEventListener('change', () => { window.__log.switchToggles += 1; });
  </script>
</body>
</html>`;

async function main() {
  const chrome = findChromeBinary();
  if (!chrome) {
    console.log("SKIP haptics_overlay.mjs: Chrome binary not found");
    process.exit(0);
  }
  const server = http.createServer((_req, res) => {
    res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
    res.end(HARNESS_HTML);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  const url = `http://127.0.0.1:${port}/`;

  const proc = await launchHeadlessChrome(chrome);
  let cdp;
  try {
    cdp = await connectFirstPage(proc);
    await cdp.send("Page.enable");
    await cdp.send("Page.navigate", { url });
    for (let i = 0; i < 40; i++) {
      if (await evalJs(cdp, "Boolean(document.getElementById('haptic-btn'))")) break;
      await new Promise((r) => setTimeout(r, 50));
    }

    // 1. Click center of haptic button -> 1 Press at #app, 1 native switch toggle, 0 leaked input/change.
    const box = await evalJs(
      cdp,
      `(() => { const r = document.getElementById('haptic-btn').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`
    );
    await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: box.x, y: box.y, button: "left", buttons: 1, clickCount: 1 });
    await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: box.x, y: box.y, button: "left", buttons: 0, clickCount: 1 });
    await new Promise((r) => setTimeout(r, 100));

    const log1 = await evalJs(cdp, "window.__log");
    if (log1.rootClicks !== 1 || log1.rootInputs !== 0 || log1.rootChanges !== 0 || log1.switchToggles !== 1) {
      throw new Error(`Unexpected click log: ${JSON.stringify(log1)}`);
    }
    console.log("PASS single trusted click -> 1 root Press, 1 switch toggle, 0 leaked input/change");

    // 2. Disabled switch does not toggle on click.
    await evalJs(cdp, "document.querySelector('[data-nv-haptic-input]').disabled = true;");
    await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x: box.x, y: box.y, button: "left", buttons: 1, clickCount: 1 });
    await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: box.x, y: box.y, button: "left", buttons: 0, clickCount: 1 });
    await new Promise((r) => setTimeout(r, 100));
    const log2 = await evalJs(cdp, "window.__log");
    if (log2.switchToggles !== 1 || log2.rootInputs !== 0 || log2.rootChanges !== 0) {
      throw new Error(`Disabled switch must not toggle: ${JSON.stringify(log2)}`);
    }
    console.log("PASS disabled switch stays silent");

    // 3. Tab order skips hidden switch input (`before` -> `haptic-btn` -> `after`).
    await evalJs(cdp, "document.getElementById('before').focus()");
    const tab = async () => {
      await cdp.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
      await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
      return evalJs(cdp, "document.activeElement?.id || document.activeElement?.tagName");
    };
    const f1 = await tab();
    const f2 = await tab();
    if (f1 !== "haptic-btn" || f2 !== "after") {
      throw new Error(`Tab order polluted by hidden switch: got ${f1} -> ${f2}`);
    }
    console.log("PASS Tab focus order skips hidden switch input");

    // 4. Overlay inherits touch-action: pan-y from parent.
    const ta = await evalJs(cdp, "getComputedStyle(document.querySelector('[data-nv-haptic]')).touchAction");
    if (ta !== "pan-y") {
      throw new Error(`Expected inherited touch-action 'pan-y', got '${ta}'`);
    }
    console.log("PASS touch-action: inherit preserves scroll gesture");
  } finally {
    cdp?.close?.();
    await stopChrome(proc);
    server.close();
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
