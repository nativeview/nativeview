// Live headless Chrome CDP verification of Kitchen Sink's Angular Drag & RotaryDial showcase:
// - Bounded £0–£100 dial: circular drag crossing ±180°, rubber-band overscroll & spring-back,
//   detent ticks, WAI-ARIA slider attributes, keyboard Arrow/Page/Home/End stepping,
//   parent scroll non-hijack (desktop + mobile touch emulation).
// - Unbounded inertial spinner: high-velocity flick across ±180°, coasting inertia after release,
//   detent settle, and `prefers-reduced-motion` instant snap.
// - Glass knob material toggle + screenshots for visual inspection.
// Usage: node hosts/web-shell/e2e/kitchen_sink/angular_drag_probe.mjs [out-dir]
import fs from "node:fs";
import path from "node:path";
import {
  connectFirstPage,
  evalJs,
  findChromeBinary,
  launchHeadlessChrome,
  startStaticServer,
  stopChrome,
} from "../cdp.mjs";
import { WEB_SHELL_DIR, clickElement, findByTestId, pressKey, waitForCondition } from "../helpers.mjs";
import { setViewport } from "./helpers.mjs";

const out = process.argv[2] || "/tmp/nv-angular-web";
const bundle = process.env.NV_WEB_BUNDLE || "dev";
fs.mkdirSync(out, { recursive: true });

const { server, port } = await startStaticServer(WEB_SHELL_DIR);
const chrome = await launchHeadlessChrome(findChromeBinary());
const cdp = await connectFirstPage(chrome);

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const check = (cond, msg) => {
  if (!cond) throw new Error(`FAIL: ${msg}`);
  console.log("ok:", msg);
};

async function shotCard(name) {
  await sleep(80);
  const rect = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="ks-angular-drag-card"]');
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { x: Math.max(0, r.x), y: Math.max(0, r.y), width: Math.min(r.width, window.innerWidth), height: Math.min(r.height, window.innerHeight - Math.max(0, r.y)) };
    })()`
  );
  const params = rect && rect.width > 10 && rect.height > 10
    ? { format: "png", clip: { x: rect.x, y: rect.y, width: rect.width, height: rect.height, scale: 1 } }
    : { format: "png" };
  const { data } = await cdp.send("Page.captureScreenshot", params);
  const file = path.join(out, `${name}.png`);
  fs.writeFileSync(file, Buffer.from(data, "base64"));
  return file;
}

async function getDialGeom(testId) {
  return evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="${testId}"]');
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { cx: r.left + r.width / 2, cy: r.top + r.height / 2, radius: Math.min(r.width, r.height) * 0.38, width: r.width, height: r.height };
    })()`
  );
}

async function getScrollSnapshot(testId) {
  return evalJs(
    cdp,
    `(() => {
      let el = document.querySelector('[data-testid="${testId}"]');
      const scrollers = [];
      while (el) {
        if (el.scrollHeight > el.clientHeight + 2) {
          scrollers.push({ tag: el.tagName, tid: el.getAttribute('data-testid') || '', top: el.scrollTop });
        }
        el = el.parentElement;
      }
      return { winY: window.scrollY, scrollers };
    })()`
  );
}

async function mouseDragArc(geom, startDeg, endDeg, steps, stepMs, { release = true } = {}) {
  const pt = (deg) => {
    const rad = (deg * Math.PI) / 180;
    return { x: geom.cx + geom.radius * Math.cos(rad), y: geom.cy + geom.radius * Math.sin(rad) };
  };
  const p0 = pt(startDeg);
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: p0.x, y: p0.y, button: "none" });
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mousePressed",
    x: p0.x,
    y: p0.y,
    button: "left",
    buttons: 1,
    clickCount: 1,
  });
  await sleep(16);
  let last = p0;
  for (let i = 1; i <= steps; i++) {
    const deg = startDeg + ((endDeg - startDeg) * i) / steps;
    last = pt(deg);
    await cdp.send("Input.dispatchMouseEvent", {
      type: "mouseMoved",
      x: last.x,
      y: last.y,
      button: "left",
      buttons: 1,
    });
    if (stepMs > 0) await sleep(stepMs);
  }
  if (release) {
    await cdp.send("Input.dispatchMouseEvent", {
      type: "mouseReleased",
      x: last.x,
      y: last.y,
      button: "left",
      buttons: 0,
      clickCount: 1,
    });
  }
  return last;
}

try {
  await setViewport(cdp, 1280, 900, false);
  await cdp.send("Page.navigate", {
    url: `http://127.0.0.1:${port}/?app=kitchen-sink&ws=off&bundle=${bundle}&reset=1`,
  });
  await waitForCondition(
    cdp,
    "KitchenSinkApp mounted",
    () => Boolean(document.querySelector('[data-testid="ks-nav-motion"]')),
    60000
  );

  await clickElement(cdp, findByTestId("ks-nav-motion"), "Navigate to Motion section");
  await waitForCondition(
    cdp,
    "Angular Drag showcase card mounted",
    () => Boolean(document.querySelector('[data-testid="ks-angular-bounded-dial"]')),
    15000
  );
  await evalJs(
    cdp,
    `document.querySelector('[data-testid="ks-angular-drag-card"]')?.scrollIntoView({ block: 'start' })`
  );
  await sleep(250);
  await shotCard("web-01-rest");

  // 1. Verify WAI-ARIA slider semantics and touch-action: none.
  const aria = await evalJs(
    cdp,
    `(() => {
      const el = document.querySelector('[data-testid="ks-angular-bounded-dial"]');
      return {
        role: el.getAttribute('role'),
        valuemin: el.getAttribute('aria-valuemin'),
        valuemax: el.getAttribute('aria-valuemax'),
        valuenow: el.getAttribute('aria-valuenow'),
        valuetext: el.getAttribute('aria-valuetext'),
        label: el.getAttribute('aria-label'),
        touchAction: getComputedStyle(el).touchAction,
        tabIndex: el.getAttribute('tabindex'),
      };
    })()`
  );
  check(aria.role === "slider", `role="slider" (${aria.role})`);
  check(aria.valuemin === "0" && aria.valuemax === "100", `bounds 0..100 (${aria.valuemin}..${aria.valuemax})`);
  check(aria.valuenow === "35", `initial aria-valuenow=35 (${aria.valuenow})`);
  check(aria.valuetext === "£35", `initial aria-valuetext="£35" (${aria.valuetext})`);
  check(aria.touchAction === "none", `computed touch-action="none" (${aria.touchAction})`);

  // 2. Drag bounded dial clockwise across ±180° (135° -> 180° -> 270° -> 360° -> 455° overscroll).
  const boundedGeom = await getDialGeom("ks-angular-bounded-dial");
  const scrollBefore = await getScrollSnapshot("ks-angular-bounded-dial");
  const lastOver = await mouseDragArc(boundedGeom, 145, 455, 24, 14, { release: false });
  await sleep(60);

  const midOverscroll = await evalJs(
    cdp,
    `({
      valueText: document.querySelector('[data-testid="ks-angular-bounded-value"]')?.textContent,
      readout: document.querySelector('[data-testid="ks-angular-bounded-readout"]')?.textContent,
      valuenow: document.querySelector('[data-testid="ks-angular-bounded-dial"]')?.getAttribute('aria-valuenow'),
    })`
  );
  const scrollMid = await getScrollSnapshot("ks-angular-bounded-dial");
  await shotCard("web-02-bounded-overscroll");
  check(midOverscroll.valuenow === "100", `drag across ±180° reached £100 (${JSON.stringify(midOverscroll)})`);
  check(
    (midOverscroll.readout || "").includes("Overscroll: +"),
    `rubber-band overscroll active while held (${midOverscroll.readout})`
  );
  check(
    JSON.stringify(scrollBefore) === JSON.stringify(scrollMid),
    `parent scroll did not move during circular drag (${JSON.stringify(scrollMid)})`
  );

  // Release and verify spring-back settles at £100 with zero overscroll.
  await cdp.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: lastOver.x,
    y: lastOver.y,
    button: "left",
    buttons: 0,
    clickCount: 1,
  });
  await sleep(700);
  const settledBounded = await evalJs(
    cdp,
    `({
      valueText: document.querySelector('[data-testid="ks-angular-bounded-value"]')?.textContent,
      readout: document.querySelector('[data-testid="ks-angular-bounded-readout"]')?.textContent,
      valuenow: document.querySelector('[data-testid="ks-angular-bounded-dial"]')?.getAttribute('aria-valuenow'),
    })`
  );
  await shotCard("web-03-bounded-settled");
  check(
    settledBounded.valuenow === "100" && !(settledBounded.readout || "").includes("Overscroll:"),
    `rubber-band sprang back cleanly (${JSON.stringify(settledBounded)})`
  );

  // 3. Keyboard APG navigation on bounded dial (Home -> ArrowRight -> PageUp -> End -> ArrowLeft).
  await evalJs(cdp, `document.querySelector('[data-testid="ks-angular-bounded-dial"]')?.focus()`);
  await sleep(40);
  const readNow = () =>
    evalJs(cdp, `document.querySelector('[data-testid="ks-angular-bounded-dial"]')?.getAttribute('aria-valuenow')`);

  await pressKey(cdp, { key: "Home", code: "Home", windowsVirtualKeyCode: 36 });
  await sleep(60);
  check((await readNow()) === "0", `Home -> 0 (got ${await readNow()})`);

  await pressKey(cdp, { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
  await sleep(60);
  check((await readNow()) === "5", `ArrowRight -> 5 (got ${await readNow()})`);

  await pressKey(cdp, { key: "ArrowUp", code: "ArrowUp", windowsVirtualKeyCode: 38 });
  await sleep(60);
  check((await readNow()) === "10", `ArrowUp -> 10 (got ${await readNow()})`);

  await pressKey(cdp, { key: "PageUp", code: "PageUp", windowsVirtualKeyCode: 33 });
  await sleep(60);
  check((await readNow()) === "30", `PageUp -> 30 (got ${await readNow()})`);

  await pressKey(cdp, { key: "End", code: "End", windowsVirtualKeyCode: 35 });
  await sleep(60);
  check((await readNow()) === "100", `End -> 100 (got ${await readNow()})`);

  await pressKey(cdp, { key: "ArrowLeft", code: "ArrowLeft", windowsVirtualKeyCode: 37 });
  await sleep(60);
  check((await readNow()) === "95", `ArrowLeft -> 95 (got ${await readNow()})`);

  // 4. Unbounded inertial spinner flick across ±180° (140° -> 260° fast) and verify coasting after release!
  const spinnerGeom = await getDialGeom("ks-angular-spinner-dial");
  await mouseDragArc(spinnerGeom, 140, 260, 6, 12, { release: true });
  const immediatelyAfter = await evalJs(
    cdp,
    `document.querySelector('[data-testid="ks-angular-spinner-readout"]')?.textContent`
  );
  await sleep(900);
  const afterCoast = await evalJs(
    cdp,
    `document.querySelector('[data-testid="ks-angular-spinner-readout"]')?.textContent`
  );
  await shotCard("web-04-spinner-settled");

  const parseTotal = (s) => {
    const m = /Total:\s*(-?\d+)°/.exec(s || "");
    return m ? Number(m[1]) : NaN;
  };
  const parseTicks = (s) => {
    const m = /Ticks:\s*(\d+)/.exec(s || "");
    return m ? Number(m[1]) : 0;
  };
  const total0 = parseTotal(immediatelyAfter);
  const total1 = parseTotal(afterCoast);
  const ticks1 = parseTicks(afterCoast);
  check(
    total1 > total0 + 25 && ticks1 >= 6,
    `spinner coasted after release (${immediatelyAfter} -> ${afterCoast})`
  );

  // 5. Reduced motion toggle: flick snaps directly onto detent without coasting.
  await clickElement(cdp, findByTestId("ks-angular-reduced-motion"), "Enable reduced motion");
  await sleep(80);
  await clickElement(cdp, findByTestId("ks-angular-spinner-reset"), "Reset spinner");
  await sleep(80);
  await mouseDragArc(spinnerGeom, 150, 210, 5, 12, { release: true });
  await sleep(40);
  const rmImmediate = await evalJs(
    cdp,
    `document.querySelector('[data-testid="ks-angular-spinner-readout"]')?.textContent`
  );
  await sleep(450);
  const rmLater = await evalJs(
    cdp,
    `document.querySelector('[data-testid="ks-angular-spinner-readout"]')?.textContent`
  );
  check(
    parseTotal(rmImmediate) === parseTotal(rmLater),
    `reduced motion snapped immediately without coasting (${rmImmediate} vs ${rmLater})`
  );

  // 6. Glass knob toggle visual screenshot.
  await clickElement(cdp, findByTestId("ks-angular-glass-toggle"), "Enable Glass material");
  await sleep(160);
  await shotCard("web-05-glass");

  // 7. Mobile (390x844) touch drag vertical arc around bounded dial: must NOT scroll parent page!
  await setViewport(cdp, 390, 844, true);
  await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await evalJs(
    cdp,
    `document.querySelector('[data-testid="ks-angular-bounded-panel"]')?.scrollIntoView({ block: 'center' })`
  );
  await sleep(200);
  const mobileGeom = await getDialGeom("ks-angular-bounded-dial");
  const mobScrollBefore = await getScrollSnapshot("ks-angular-bounded-dial");
  const mobValBefore = await readNow();

  const touchPt = (deg) => {
    const rad = (deg * Math.PI) / 180;
    return [{ x: Math.round(mobileGeom.cx + mobileGeom.radius * Math.cos(rad)), y: Math.round(mobileGeom.cy + mobileGeom.radius * Math.sin(rad)), id: 1 }];
  };
  await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: touchPt(140) });
  for (let i = 1; i <= 12; i++) {
    const deg = 140 + (140 * i) / 12; // sweeps vertically upward through 180° to 280°
    await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: touchPt(deg) });
    await sleep(16);
  }
  await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await sleep(200);

  const mobScrollAfter = await getScrollSnapshot("ks-angular-bounded-dial");
  const mobValAfter = await readNow();
  await shotCard("web-06-mobile");
  check(
    mobValAfter !== mobValBefore,
    `mobile touch drag updated dial value (${mobValBefore} -> ${mobValAfter})`
  );
  check(
    JSON.stringify(mobScrollBefore) === JSON.stringify(mobScrollAfter),
    `mobile touch drag did not hijack parent scroll (${JSON.stringify(mobScrollAfter)})`
  );

  console.log("ALL WEB ANGULAR DRAG CHECKS PASSED");
} finally {
  cdp.close();
  await stopChrome(chrome);
  server.close();
}
