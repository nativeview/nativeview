/**
 * Live headless Chrome CDP suite for `nativeview-gestures-web` (`nv_probe_gestures_*`, dev bundle).
 * Trusted CDP mouse, touch and ctrl+wheel input runs through the real lazily attached DOM
 * listeners, the shared Rust `GestureEngineState` and the coalesced `setTimeout` / rAF timer:
 *
 *   1. CSS `touch-action` per node (`none`, `manipulation`, `pan-y`, `auto`)
 *   2. Gesture listeners exist only while `nv.gesture` rows are mounted (0 after rows detach)
 *   3. ctrl+wheel over a pinch node: `defaultPrevented`, Pinch Began/Active/Update, timer-driven End;
 *      a plain wheel ends a running burst at once; over a node without pinch: not prevented, no events
 *   4. Two-finger touch pinch (scale follows the contact distance)
 *   5. Mouse pan released outside the surface still ends (document-level move/up)
 *   6. Single tap fired by the double-tap window timer; double tap
 *   7. Window blur cancels a running pan
 *   8. Removing a node mid-gesture cancels its pan on the next frame
 *   9. A gesture that ends on a timer after the last row left releases every listener (no commit)
 *  10. The click a browser derives from a drag never reaches the page, also after a key press or a
 *      lost window focus in the middle of it; clicks of the keyboard and of a tap do
 *  11. One drag does one thing (`nv_probe_gesture_claims_*`, an app on the real runtime): a swipe on a
 *      row in a page that people swipe too moves only the row, with a mouse and with a finger
 */

function assert(cond, msg) {
  if (!cond) throw new Error(`[Gestures Web] ${msg}`);
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const TYPES = [
  "pointerdown", "pointermove", "pointerup", "pointercancel", "wheel",
  "gesturestart", "gesturechange", "gestureend", "contextmenu", "visibilitychange", "blur",
  "scroll", "resize",
];

/** `{ "<target>:<type>": count }` of gesture-relevant listeners on the probe root, document, window. */
async function listenerCounts(cdp) {
  const counts = {};
  const targets = [
    ["root", "document.getElementById('nv-gesture-probe')"],
    ["document", "document"],
    ["window", "window"],
  ];
  for (const [label, expression] of targets) {
    const { result } = await cdp.send("Runtime.evaluate", { expression });
    if (!result.objectId) continue;
    const { listeners } = await cdp.send("DOMDebugger.getEventListeners", { objectId: result.objectId });
    for (const l of listeners) {
      if (!TYPES.includes(l.type)) continue;
      const key = `${label}:${l.type}`;
      counts[key] = (counts[key] || 0) + 1;
    }
  }
  return counts;
}

const diff = (after, before) =>
  Object.fromEntries(
    [...new Set([...Object.keys(after), ...Object.keys(before)])]
      .map((k) => [k, (after[k] || 0) - (before[k] || 0)])
      .filter(([, d]) => d !== 0)
  );

/** Parsed `kind:node:slot:phase:value` records drained from the probe. */
async function drain(evalJs, cdp) {
  const raw = await evalJs(cdp, `window.__nvWasmMod.nv_probe_gestures_drain()`);
  assert(!raw.startsWith("FAIL"), raw);
  return raw
    .split(";")
    .filter(Boolean)
    .map((r) => {
      const [kind, node, slot, phase, value] = r.split(":");
      return { kind, node, slot: Number(slot), phase, value: Number(value) };
    });
}

const fmt = (evs) => evs.map((e) => `${e.kind}:${e.node}:${e.slot}:${e.phase}:${e.value}`).join(" ");

const mouse = (cdp, type, x, y, extra = {}) =>
  cdp.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1, ...extra });

async function click(cdp, x, y) {
  await mouse(cdp, "mousePressed", x, y, { buttons: 1 });
  await mouse(cdp, "mouseReleased", x, y, { buttons: 0 });
}

const key = async (cdp, name, windowsVirtualKeyCode, text) => {
  const ev = { key: name, code: name, windowsVirtualKeyCode };
  await cdp.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", text, ...ev });
  await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", ...ev });
};

/** Drags on the row, does `midway` with the button still down, moves on and releases on the row. */
async function dragRow(cdp, midway) {
  await mouse(cdp, "mousePressed", 280, 220, { buttons: 1 });
  for (const x of [300, 330, 350]) await mouse(cdp, "mouseMoved", x, 220, { buttons: 1 });
  await midway?.();
  await mouse(cdp, "mouseMoved", 360, 220, { buttons: 1 });
  await mouse(cdp, "mouseReleased", 360, 220, { buttons: 0 });
}

/** Every trusted click that reaches the page, as `target:detail`. */
async function checkDerivedClicks(cdp, evalJs) {
  await evalJs(
    cdp,
    `(() => {
      window.__gpClicks = [];
      window.__gpClickFn = (e) => e.isTrusted && window.__gpClicks.push(
        (e.target.closest('[data-testid]')?.dataset.testid ?? e.target.id) + ':' + e.detail);
      document.addEventListener('click', window.__gpClickFn);
      const button = Object.assign(document.createElement('button'), { id: 'gp-key', textContent: 'key' });
      button.style.cssText = 'position:fixed;left:500px;top:0;z-index:2147483647';
      document.body.append(button);
    })()`
  );
  const expectClicks = async (what, expected) => {
    await sleep(16);
    const got = await evalJs(cdp, `window.__gpClicks.splice(0)`);
    assert(JSON.stringify(got) === JSON.stringify(expected), `${what}: ${JSON.stringify(got)}`);
  };
  try {
    await click(cdp, 330, 220);
    await expectClicks("a tap on a draggable node clicks", ["gp-row:1"]);
    await dragRow(cdp);
    await expectClicks("the click of a drag is swallowed", []);
    for (const [name, code] of [["Escape", 27], ["Shift", 16], ["Meta", 91], ["a", 65]]) {
      await dragRow(cdp, () => key(cdp, name, code));
      await expectClicks(`the click of a drag with ${name} pressed is swallowed`, []);
    }
    await dragRow(cdp, async () => {
      await evalJs(cdp, `document.getElementById('gp-key').focus()`);
      await key(cdp, "Enter", 13, "\r");
      await expectClicks("a key clicks during a drag", ["gp-key:0"]);
    });
    await expectClicks("the drag still swallows its own click after that", []);
    await dragRow(cdp, () => evalJs(cdp, `window.dispatchEvent(new Event('blur'))`));
    await expectClicks("the click of a drag that lost the window focus is swallowed", []);
    await click(cdp, 330, 220);
    await expectClicks("the next tap clicks", ["gp-row:1"]);
  } finally {
    await evalJs(
      cdp,
      `document.removeEventListener('click', window.__gpClickFn); document.getElementById('gp-key').remove()`
    );
  }
}

/** Where a drag from `from` to `to` stops on its way. Small steps meet every threshold on its own. */
function stops(from, to, step) {
  const count = Math.floor(Math.abs(to - from) / step);
  return Array.from({ length: count }, (_, i) => from + Math.sign(to - from) * step * (i + 1));
}

/** Controls that the browser drags by itself keep their drag in a row that swipes. */
async function checkControlsKeepTheirDrag(evalJs, drags, take) {
  // Like a control that an app puts there: 300 wide, at the left of the row, one below the other.
  await evalJs(`document.querySelector('[data-testid="gc-row"]').insertAdjacentHTML("beforeend", [
    '<input type=range min=0 max=100 value=0 data-c=range>',
    '<input type=range min=0 max=100 value=0 disabled data-c=off>',
    '<input value="words that people select with a mouse in this field" data-c=field>',
  ].map((html, i) => html.replace(">", ' style="position:absolute;box-sizing:border-box;border:0;padding:0;margin:0;'
    + 'left:0;width:300px;height:20px;top:' + (10 + i * 30) + 'px">')).join(""))`);
  const control = (name, what) => evalJs(`((el) => ${what})(document.querySelector('[data-c=${name}]'))`);
  for (const [device, drag] of Object.entries(drags)) {
    for (const step of [1, 7, 60]) {
      await control("range", "{ el.value = 0; }");
      await drag(120, step, 30, 270);
      await sleep(50);
      const [did, value] = [await take(), Number(await control("range", "el.value"))];
      assert(did === "" && value >= 75, `${device} drags a slider in the row in steps of ${step}: "${did}", at ${value}`);
      // Nobody can drag this one, so the row has the press.
      await drag(150, step, 30, 270);
      await sleep(50);
      const off = await take();
      assert(off === "row", `${device} drags over a disabled slider in steps of ${step}: "${off}"`);
    }
  }
  await drags.mouse(180, 7, 30, 270);
  await sleep(50);
  const [did, selected] = [await take(), await control("field", "el.selectionEnd - el.selectionStart")];
  assert(did === "" && selected > 10, `the mouse selects the text of a field in the row: "${did}", ${selected} characters`);
  await evalJs(`document.querySelectorAll("[data-c]").forEach((el) => el.remove())`);

  // A minute of silence, 8 kHz and 8 bit.
  await evalJs(`(async () => {
    const samples = 60 * 8000, head = new DataView(new ArrayBuffer(44));
    const text = (at, word) => [...word].forEach((c, i) => head.setUint8(at + i, c.charCodeAt(0)));
    text(0, "RIFF"); head.setUint32(4, 36 + samples, true); text(8, "WAVEfmt "); head.setUint32(16, 16, true);
    head.setUint16(20, 1, true); head.setUint16(22, 1, true); head.setUint32(24, 8000, true); head.setUint32(28, 8000, true);
    head.setUint16(32, 1, true); head.setUint16(34, 8, true); text(36, "data"); head.setUint32(40, samples, true);
    const el = document.createElement("audio");
    Object.assign(el, { controls: true, src: URL.createObjectURL(new Blob([head, new Uint8Array(samples).fill(128)], { type: "audio/wav" })) });
    el.dataset.c = "audio";
    el.style.cssText = "position:absolute;left:0;top:20px;width:400px;height:54px";
    document.querySelector('[data-testid="gc-row"]').append(el);
    await new Promise((ready) => el.addEventListener("canplay", ready, { once: true }));
  })()`);
  await sleep(200);
  for (const [device, drag] of Object.entries(drags)) {
    await control("audio", "{ el.currentTime = 0; }");
    await drag(147, 5, 170, 250);
    await sleep(50);
    const [did, time] = [await take(), await control("audio", "el.currentTime")];
    assert(did === "" && time > 20, `${device} drags the time of a player in the row: "${did}", at ${time} s`);
  }
  await control("audio", "{ URL.revokeObjectURL(el.src); el.remove(); }");
  console.log("    a slider, a field and a player in the row keep their drag");
}

async function checkOneDragDoesOneThing(cdp, evalJs) {
  const touch = (type, points) => cdp.send("Input.dispatchTouchEvent", {
    type, touchPoints: points.map(([x, y]) => ({ x, y, id: 1, radiusX: 1, radiusY: 1, force: 1 })),
  });
  const drags = {
    mouse: async (y, step, from = 300, to = 180) => {
      await mouse(cdp, "mousePressed", from, y, { buttons: 1 });
      for (const x of stops(from, to, step)) await mouse(cdp, "mouseMoved", x, y, { buttons: 1 });
      await mouse(cdp, "mouseReleased", to, y, { buttons: 0 });
    },
    touch: async (y, step, from = 300, to = 180) => {
      await touch("touchStart", [[from, y]]);
      for (const x of stops(from, to, step)) await touch("touchMove", [[x, y]]);
      await touch("touchEnd", []);
    },
  };
  const take = () => evalJs(cdp, `window.__nvWasmMod.nv_probe_gesture_claims_take()`);
  const mount = () => evalJs(cdp, `window.__nvWasmMod.nv_probe_gesture_claims_mount()`);
  const unmount = () => evalJs(cdp, `window.__nvWasmMod.nv_probe_gesture_claims_unmount()`);
  // The first app on the page with pointer listeners makes the other one attach its own, once.
  await mount();
  await sleep(100);
  await unmount();
  await sleep(100);
  const baseline = await listenerCounts(cdp);
  await mount();
  try {
    await sleep(100);
    for (const [device, drag] of Object.entries(drags)) {
      for (const step of [1, 7, 60]) {
        // Twice: the mouse keeps its id, and what one press claimed must not reach the next.
        for (const [where, y, expected] of [["the row", 150, "row"], ["the row", 150, "row"], ["the page", 250, "pager"]]) {
          await drag(y, step);
          await sleep(50);
          const did = await take();
          assert(did === expected, `${device} drags ${where} in steps of ${step}: "${did}"`);
        }
      }
    }
    await checkControlsKeepTheirDrag((js) => evalJs(cdp, js), drags, take);
    for (const [device, drag] of Object.entries(drags)) {
      for (const step of [1, 7, 60]) {
        // The page watches its edge, also under the row. What goes to the other side, it gives up.
        for (const [where, from, to, expected] of [["the edge", 5, 245, "pager"], ["the edge outwards", 18, 0, "row"]]) {
          if (step > Math.abs(to - from)) continue;
          await drag(150, step, from, to);
          await sleep(50);
          const did = await take();
          assert(did === expected, `${device} drags from ${where} over the row in steps of ${step}: "${did}"`);
        }
      }
    }
  } finally {
    await unmount();
  }
  const left = diff(await listenerCounts(cdp), baseline);
  assert(Object.keys(left).length === 0, `listeners left after the app: ${JSON.stringify(left)}`);
  console.log("    one drag moves one thing: the row or the page, with a mouse and with a finger");
}

export async function runGesturesWebSuite({ cdp, evalJs }) {
  console.log("==> [Gestures Web] touch-action, lazy listeners, ctrl+wheel, touch, mouse, timers, blur...");
  await cdp.send("Emulation.setDeviceMetricsOverride", { width: 1280, height: 840, deviceScaleFactor: 1, mobile: false });
  await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });

  const baseline = await listenerCounts(cdp);
  const mounted = await evalJs(cdp, `window.__nvWasmMod.nv_probe_gestures_mount()`);
  assert(mounted.startsWith("PASS:"), `mount: ${mounted}`);
  try {
    // 1. touch-action.
    const actions = await evalJs(
      cdp,
      `Object.fromEntries(["gp-card", "gp-button", "gp-row", "gp-plain"].map((t) =>
        [t, getComputedStyle(document.querySelector('#nv-gesture-probe [data-testid="' + t + '"]')).touchAction]))`
    );
    assert(
      actions["gp-card"] === "none" && actions["gp-button"] === "manipulation" &&
        actions["gp-row"] === "pan-y" && actions["gp-plain"] === "auto",
      `touch-action: ${JSON.stringify(actions)}`
    );

    // 2. Listeners while rows are mounted.
    const live = diff(await listenerCounts(cdp), baseline);
    for (const k of ["root:pointerdown", "root:wheel", "root:gesturestart", "root:contextmenu", "document:pointermove",
      "document:pointerup", "document:pointercancel", "document:gesturechange", "document:gestureend",
      "document:scroll", "document:visibilitychange", "window:blur", "window:resize"]) {
      assert(live[k] === 1, `expected one ${k} listener while rows are mounted: ${JSON.stringify(live)}`);
    }

    // 3. ctrl+wheel pinch.
    await evalJs(
      cdp,
      `window.__gpWheel = []; window.__gpWheelFn = (e) => window.__gpWheel.push([e.ctrlKey, e.defaultPrevented]);
       window.addEventListener('wheel', window.__gpWheelFn)`
    );
    for (let i = 0; i < 3; i++) {
      await mouse(cdp, "mouseWheel", 160, 160, { deltaX: 0, deltaY: -40, modifiers: 2, button: "none" });
      await sleep(16);
    }
    let evs = await drain(evalJs, cdp);
    const wheelSeen = await evalJs(cdp, `window.__gpWheel`);
    assert(wheelSeen.length === 3 && wheelSeen.every(([c, p]) => c && p), `ctrl+wheel prevented: ${JSON.stringify(wheelSeen)}`);
    const pinch = evs.filter((e) => e.kind === "pinch" && e.node === "card");
    assert(
      pinch.map((e) => e.phase).join(",") === "Began,Active,Update" &&
        Math.abs(pinch[2].value - Math.exp(1.2)) < 1e-3,
      `wheel pinch: ${fmt(evs)}`
    );
    await sleep(250);
    evs = await drain(evalJs, cdp);
    assert(evs.some((e) => e.kind === "pinch" && e.phase === "End"), `idle timer ends the wheel pinch: ${fmt(evs)}`);
    // A plain wheel (ctrl released) ends a running burst at once, without the idle timer.
    for (const ctrl of [2, 2, 0]) {
      await mouse(cdp, "mouseWheel", 160, 160, { deltaX: 0, deltaY: -40, modifiers: ctrl, button: "none" });
    }
    evs = (await drain(evalJs, cdp)).filter((e) => e.kind === "pinch");
    assert(evs.length > 0 && evs[evs.length - 1].phase === "End", `plain wheel ends the burst: ${fmt(evs)}`);
    await evalJs(cdp, `window.__gpWheel = []`);
    await mouse(cdp, "mouseWheel", 330, 70, { deltaX: 0, deltaY: -40, modifiers: 2, button: "none" });
    await sleep(16);
    const plainWheel = await evalJs(cdp, `window.__gpWheel`);
    assert(plainWheel.length === 1 && !plainWheel[0][1], `no pinch node: not prevented ${JSON.stringify(plainWheel)}`);
    assert((await drain(evalJs, cdp)).length === 0, "no events over the plain node");
    await evalJs(cdp, `window.removeEventListener('wheel', window.__gpWheelFn)`);
    console.log("    ctrl+wheel: prevented over the card, Began/Active/Update + timer End; plain untouched");

    // 4. Two-finger touch pinch on the card.
    const tp = (pts) => pts.map(([x, y], i) => ({ x, y, id: i + 1, radiusX: 1, radiusY: 1, force: 1 }));
    await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: tp([[80, 160], [160, 160]]) });
    for (const x2 of [180, 200, 220, 240]) {
      await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: tp([[80, 160], [x2, 160]]) });
      await sleep(16);
    }
    await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    evs = await drain(evalJs, cdp);
    const touchPinch = evs.filter((e) => e.kind === "pinch" && e.node === "card");
    const lastUpdate = touchPinch.filter((e) => e.phase === "Update" || e.phase === "Active").pop();
    assert(lastUpdate && Math.abs(lastUpdate.value - 2) < 0.05, `touch pinch scale ~2: ${fmt(evs)}`);
    assert(touchPinch.some((e) => e.phase === "End"), `touch pinch ends: ${fmt(evs)}`);
    console.log(`    touch pinch: scale ${lastUpdate.value.toFixed(3)} for 80 -> 160 px`);

    // 5. Mouse pan on the row, released outside the surface.
    await mouse(cdp, "mousePressed", 300, 220, { buttons: 1 });
    for (const x of [320, 350, 400, 480, 520]) {
      await mouse(cdp, "mouseMoved", x, 220, { buttons: 1 });
    }
    await mouse(cdp, "mouseReleased", 520, 220, { buttons: 0 });
    evs = await drain(evalJs, cdp);
    const pan = evs.filter((e) => e.kind === "pan" && e.node === "row");
    assert(pan.some((e) => e.phase === "Active"), `row pan activates: ${fmt(evs)}`);
    const panEnd = pan.find((e) => e.phase === "End");
    assert(panEnd && Math.abs(panEnd.value - 220) < 1, `pan released outside the surface ends at +220: ${fmt(evs)}`);

    // 6. Single tap waits for the double-tap window (timer), then a double tap.
    await click(cdp, 60, 40);
    evs = await drain(evalJs, cdp);
    assert(!evs.some((e) => e.kind === "tap" && e.phase === "End"), `single tap waits: ${fmt(evs)}`);
    await sleep(500);
    evs = await drain(evalJs, cdp);
    assert(evs.some((e) => e.kind === "tap" && e.node === "button" && e.slot === 1 && e.phase === "End"), `timer fires the single tap: ${fmt(evs)}`);
    await click(cdp, 60, 40);
    await sleep(40);
    await click(cdp, 62, 40);
    await sleep(500);
    evs = await drain(evalJs, cdp);
    assert(evs.some((e) => e.kind === "tap" && e.slot === 0 && e.phase === "End" && e.value === 2), `double tap: ${fmt(evs)}`);
    assert(!evs.some((e) => e.kind === "tap" && e.slot === 1 && e.phase === "End"), `no single tap after a double: ${fmt(evs)}`);
    console.log("    tap: single tap after the double-tap window timer; double tap");

    // 7. Window blur cancels a running pan.
    await mouse(cdp, "mousePressed", 140, 200, { buttons: 1 });
    for (const x of [160, 190, 220]) await mouse(cdp, "mouseMoved", x, 200, { buttons: 1 });
    await evalJs(cdp, `window.dispatchEvent(new Event('blur'))`);
    await mouse(cdp, "mouseReleased", 220, 200, { buttons: 0 });
    evs = await drain(evalJs, cdp);
    assert(evs.some((e) => e.kind === "pan" && e.node === "card" && e.phase === "Cancelled"), `blur cancels: ${fmt(evs)}`);
    assert(!evs.some((e) => e.kind === "pan" && e.phase === "End"), `no End after blur: ${fmt(evs)}`);

    // 10. Clicks derived from drags.
    await checkDerivedClicks(cdp, evalJs);
    await drain(evalJs, cdp);
    console.log("    clicks: swallowed after every drag, delivered for taps and keys");

    // 8. Removing the card mid-pan cancels it on the next frame.
    await mouse(cdp, "mousePressed", 140, 200, { buttons: 1 });
    for (const x of [160, 190, 220]) await mouse(cdp, "mouseMoved", x, 200, { buttons: 1 });
    await drain(evalJs, cdp);
    const removed = await evalJs(cdp, `window.__nvWasmMod.nv_probe_gestures_remove_card()`);
    assert(removed.startsWith("PASS"), removed);
    await sleep(60);
    evs = await drain(evalJs, cdp);
    await mouse(cdp, "mouseReleased", 220, 200, { buttons: 0 });
    assert(evs.some((e) => e.kind === "pan" && e.node === "card" && e.phase === "Cancelled"), `removal cancels: ${fmt(evs)}`);
    console.log("    blur and node removal cancel running pans");

    // 2b. Zero listeners once no row is mounted.
    const off = await evalJs(cdp, `window.__nvWasmMod.nv_probe_gestures_set_rows(false)`);
    assert(off.startsWith("PASS"), off);
    // The removed card's contact makes no click; the bridge soon stops waiting for one.
    await sleep(500);
    const idle = diff(await listenerCounts(cdp), baseline);
    assert(Object.keys(idle).length === 0, `listeners left without rows: ${JSON.stringify(idle)}`);
    const rowAction = await evalJs(cdp, `getComputedStyle(document.querySelector('#nv-gesture-probe [data-testid="gp-row"]')).touchAction`);
    assert(rowAction === "auto", `touch-action restored on detach: ${rowAction}`);
    const on = await evalJs(cdp, `window.__nvWasmMod.nv_probe_gestures_set_rows(true)`);
    assert(on.startsWith("PASS"), on);
    assert((diff(await listenerCounts(cdp), baseline)["root:pointerdown"] || 0) === 1, "re-attached with rows");
    console.log("    listeners: present with rows, 0 after rows detach, back on re-attach");

    // 9. A tap waiting for the double-tap window when its row detaches: the cancellation runs
    // on the next frame, with no commit after it, and the listeners still go.
    await click(cdp, 60, 40);
    const detached = await evalJs(cdp, `window.__nvWasmMod.nv_probe_gestures_set_rows(false)`);
    assert(detached.startsWith("PASS"), detached);
    await sleep(400);
    const released = diff(await listenerCounts(cdp), baseline);
    assert(Object.keys(released).length === 0, `listeners left after a timer-ended gesture: ${JSON.stringify(released)}`);
    await drain(evalJs, cdp);
    console.log("    listeners released after a gesture ended on a timer without a commit");
  } finally {
    await evalJs(cdp, `window.__nvWasmMod.nv_probe_gestures_unmount()`);
    await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: false });
  }
  const after = diff(await listenerCounts(cdp), baseline);
  assert(Object.keys(after).length === 0, `listeners left after unmount: ${JSON.stringify(after)}`);
  await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  try {
    await checkOneDragDoesOneThing(cdp, evalJs);
  } finally {
    await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: false });
  }
  console.log("==> [Gestures Web] PASS");
}
