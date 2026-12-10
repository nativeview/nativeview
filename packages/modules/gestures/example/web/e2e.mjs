#!/usr/bin/env node
/**
 * Gesture Lab in headless Chrome with trusted CDP input (`Input.dispatchMouseEvent`,
 * `Input.dispatchTouchEvent`, ctrl + `mouseWheel`), so the real browser decides hit testing,
 * `touch-action` and default handling. Serves `web/` (build `web/pkg` first, see the README),
 * asserts the DOM the app renders, and writes screenshots (desktop dark / light, phone) to
 * `<out-dir>`.
 *
 *   node packages/modules/gestures/example/web/e2e.mjs <out-dir>
 */

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import {
  connectFirstPage,
  evalJs,
  findChromeBinary,
  launchHeadlessChrome,
  startStaticServer,
  stopChrome,
} from "../../../../../hosts/web-shell/e2e/cdp.mjs";

const webDir = path.dirname(fileURLToPath(import.meta.url));
const outDir = path.resolve(process.argv[2] || ".");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function assert(cond, msg) {
  if (!cond) throw new Error(`[Gesture Lab web] ${msg}`);
}

const text = (cdp, id) => evalJs(cdp, `document.querySelector('[data-testid="${id}"]')?.textContent ?? ''`);
const center = async (cdp, id) =>
  JSON.parse(
    await evalJs(
      cdp,
      `(() => { const r = document.querySelector('[data-testid="${id}"]').getBoundingClientRect();
         return JSON.stringify({ x: r.left + r.width / 2, y: r.top + r.height / 2 }); })()`
    )
  );

const mouse = (cdp, type, x, y, extra = {}) =>
  cdp.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1, ...extra });

async function touch(cdp, type, points) {
  await cdp.send("Input.dispatchTouchEvent", {
    type,
    touchPoints: points.map(([x, y], id) => ({ x, y, id, radiusX: 4, radiusY: 4, force: 1 })),
  });
}

/** One-finger (or multi-finger) touch drag: each point moves by `by[i]` in `steps` moves. */
async function touchDrag(cdp, from, by, steps = 10, holdMs = 0) {
  await touch(cdp, "touchStart", from);
  if (holdMs) await sleep(holdMs);
  let at = from;
  for (let s = 1; s <= steps; s++) {
    at = from.map(([x, y], i) => [x + (by[i][0] * s) / steps, y + (by[i][1] * s) / steps]);
    await touch(cdp, "touchMove", at);
    await sleep(16);
  }
  await touch(cdp, "touchEnd", []);
  await sleep(40);
}

/** Scrolls the page with real touch drags in its gutter until `test_id` is near the top. */
async function scrollTo(cdp, testId) {
  // The right gutter belongs to the page's scroll view only.
  const gutter = Number(await evalJs(cdp, "window.innerWidth")) - 10;
  let last = Infinity;
  for (let i = 0; i < 6; i++) {
    const { y } = await center(cdp, testId);
    // Near the top, or the page reached its end.
    if (y < 420 || Math.abs(y - last) < 1) return;
    last = y;
    await touchDrag(cdp, [[gutter, 700]], [[0, -Math.min(400, y - 300)]], 12);
    await sleep(400);
  }
  throw new Error(`could not scroll ${testId} into view`);
}

async function screenshot(cdp, name) {
  const { data } = await cdp.send("Page.captureScreenshot", { format: "png" });
  const file = path.join(outDir, name);
  fs.writeFileSync(file, Buffer.from(data, "base64"));
  console.log(`    screenshot ${file}`);
}

async function load(cdp, port, { width, height, mobile, dark }) {
  await cdp.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile });
  await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: mobile, maxTouchPoints: 5 });
  await cdp.send("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-color-scheme", value: dark ? "dark" : "light" }],
  });
  await cdp.send("Page.navigate", { url: `http://127.0.0.1:${port}/index.html` });
  for (let i = 0; i < 100; i++) {
    await sleep(100);
    if ((await text(cdp, "transform-readout")).startsWith("scale")) return;
  }
  throw new Error("the showcase did not mount");
}

async function desktop(cdp, port) {
  console.log("==> desktop 1180×900, dark: mouse pan, ctrl + wheel pinch, touch-action");
  await load(cdp, port, { width: 1180, height: 900, mobile: false, dark: true });
  const ta = JSON.parse(
    await evalJs(
      cdp,
      `JSON.stringify(Object.fromEntries(['transform-stage','swipe-card-0','reorder-row-0','lab-pad','lab-edge-strip']
         .map((id) => [id, getComputedStyle(document.querySelector('[data-testid="' + id + '"]')).touchAction])))`
    )
  );
  assert(ta["transform-stage"] === "none" && ta["swipe-card-0"] === "pan-y", `touch-action ${JSON.stringify(ta)}`);

  const c = await center(cdp, "transform-stage");
  await mouse(cdp, "mousePressed", c.x, c.y, { buttons: 1 });
  for (let s = 1; s <= 8; s++) await mouse(cdp, "mouseMoved", c.x + s * 7.5, c.y + s * 3.75, { buttons: 1 });
  await mouse(cdp, "mouseReleased", c.x + 60, c.y + 30, { buttons: 0 });
  await sleep(50);
  assert((await text(cdp, "transform-readout")) === "scale 1.00× · angle 0° · offset 60, 30", await text(cdp, "transform-readout"));

  const prevented = await evalJs(
    cdp,
    `(() => { window.__nvWheelPrevented = []; document.addEventListener('wheel', (e) => setTimeout(() => window.__nvWheelPrevented.push(e.defaultPrevented), 0), { capture: true }); return 'ok'; })()`
  );
  assert(prevented === "ok", "wheel probe");
  for (let i = 0; i < 5; i++) {
    await cdp.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: c.x, y: c.y, deltaX: 0, deltaY: -12, modifiers: 2 });
    await sleep(16);
  }
  await sleep(300);
  const readout = await text(cdp, "transform-readout");
  assert(Number(readout.match(/scale ([0-9.]+)/)[1]) > 1.5, `ctrl + wheel pinch: ${readout}`);
  const flags = JSON.parse(await evalJs(cdp, "JSON.stringify(window.__nvWheelPrevented)"));
  assert(flags.length === 5 && flags.every(Boolean), `page zoom prevented: ${flags}`);
  await screenshot(cdp, "web-desktop-dark.png");

  await load(cdp, port, { width: 1180, height: 900, mobile: false, dark: false });
  await screenshot(cdp, "web-desktop-light.png");
}

async function phone(cdp, port) {
  console.log("==> phone 390×844, light: touch swipe, scroll, long press reorder, pinch");
  await load(cdp, port, { width: 390, height: 844, mobile: true, dark: false });
  const art = await center(cdp, "transform-stage");
  await touchDrag(cdp, [[art.x - 40, art.y], [art.x + 40, art.y]], [[-20, 0], [20, 0]], 10);
  const scale = Number((await text(cdp, "transform-readout")).match(/scale ([0-9.]+)/)[1]);
  assert(Math.abs(scale - 1.5) < 0.06, `two-finger pinch: ${await text(cdp, "transform-readout")}`);
  // Two contacts turning around their midpoint rotate the art (atan2(60, 80) ≈ 37°).
  await touchDrag(cdp, [[art.x - 40, art.y], [art.x + 40, art.y]], [[0, -30], [0, 30]], 10);
  const angle = Number((await text(cdp, "transform-readout")).match(/angle (-?[0-9]+)°/)[1]);
  assert(Math.abs(angle - 37) <= 3, `two-finger rotate: ${await text(cdp, "transform-readout")}`);
  await screenshot(cdp, "web-phone-canvas.png");

  await scrollTo(cdp, "panel-swipe");
  const card = await center(cdp, "swipe-card-1");
  await touchDrag(cdp, [[card.x, card.y]], [[-170, 2]], 20);
  await sleep(200);
  assert((await text(cdp, "swipe-status")).startsWith("5 of 6 cards"), await text(cdp, "swipe-status"));
  const other = await center(cdp, "swipe-card-3");
  await touchDrag(cdp, [[other.x, other.y]], [[0, -90]], 10);
  await sleep(400);
  const moved = await center(cdp, "swipe-card-3");
  assert(moved.y < other.y - 20, `vertical drag scrolls the list (${other.y} → ${moved.y})`);
  assert((await text(cdp, "swipe-status")).startsWith("5 of 6 cards"), "a vertical drag dismisses nothing");
  await screenshot(cdp, "web-phone-swipe.png");

  await scrollTo(cdp, "panel-reorder");
  const row = await center(cdp, "reorder-row-0");
  await touch(cdp, "touchStart", [[row.x, row.y]]);
  await sleep(450);
  assert((await text(cdp, "reorder-status")) === "lifted Inbox · moves 0", await text(cdp, "reorder-status"));
  for (let s = 1; s <= 10; s++) {
    await touch(cdp, "touchMove", [[row.x, row.y + s * 10.2]]);
    await sleep(16);
  }
  await screenshot(cdp, "web-phone-reorder-lifted.png");
  await touch(cdp, "touchEnd", []);
  await sleep(100);
  assert((await text(cdp, "reorder-order")) === "Today · Upcoming · Inbox · Projects · Archive", await text(cdp, "reorder-order"));

  await scrollTo(cdp, "panel-lab");
  const pad = await center(cdp, "lab-pad");
  await touchDrag(cdp, [[pad.x - 60, pad.y]], [[90, 0]], 10);
  assert((await text(cdp, "lab-pad-status")).endsWith("activated ×1"), await text(cdp, "lab-pad-status"));
  await touch(cdp, "touchStart", [[pad.x - 30, pad.y], [pad.x + 30, pad.y]]);
  await sleep(60);
  await touch(cdp, "touchEnd", []);
  await sleep(60);
  assert((await text(cdp, "lab-two-finger-status")) === "Two-finger taps ×1", await text(cdp, "lab-two-finger-status"));
  await touchDrag(cdp, [[4, 500]], [[110, 2]], 10);
  assert((await text(cdp, "lab-edge-status")) === "Left-edge swipe: recognized ×1", await text(cdp, "lab-edge-status"));
  await screenshot(cdp, "web-phone-lab.png");
}

const { server, port } = await startStaticServer(webDir);
const chrome = await launchHeadlessChrome(findChromeBinary());
let failed = false;
try {
  fs.mkdirSync(outDir, { recursive: true });
  const cdp = await connectFirstPage(chrome);
  await cdp.send("Page.enable");
  await cdp.send("Runtime.enable");
  await desktop(cdp, port);
  await phone(cdp, port);
  console.log("PASS: Gesture Lab web e2e");
} catch (e) {
  failed = true;
  console.error(e);
} finally {
  await stopChrome(chrome);
  server.close();
}
process.exit(failed ? 1 : 0);
