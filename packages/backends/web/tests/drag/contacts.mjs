// Run from the repository root with
// heavy test --fresh --only web-dnd-cdp -- node packages/backends/web/tests/drag/contacts.mjs
import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as pause } from "node:timers/promises";
import {
  connectFirstPage, evalJs, findChromeBinary, launchHeadlessChrome, startStaticServer, stopChrome,
} from "../../../../../hosts/web-shell/e2e/cdp.mjs";
import { navigateAndWait, setViewport } from "../../../../../scripts/e2e/chrome_cdp.mjs";
import { build, output } from "./build.mjs";

build();
writeFileSync(join(output, "index.html"), `<!doctype html>
<meta name="viewport" content="width=device-width, initial-scale=1">
<style>
body { margin: 0; height: 2500px }
#nv-root { margin: 140px 0 0 50px; width: 300px; height: 340px }
[data-testid=first] { background: teal !important }
[data-testid=other] { background: navy !important }
iframe { position: fixed; right: 0; bottom: 0; width: 20px; height: 20px }
</style>
<div id="nv-root"></div><iframe></iframe>
<script type="module">
import init, {mount, unmount} from "./board.js";
const query = new URLSearchParams(location.search);
window.ready = (async () => {
  await init();
  window.log = [];
  window.record = event => log.push(event);
  window.gone = [];
  window.unmount = unmount;
  window.node = id => document.querySelector('[data-testid=' + id + ']');
  window.action = () => getComputedStyle(node('first')).touchAction;
  window.counts = {cancel: 0, blur: 0, move: 0, pen: 0, down: 0, untrusted: 0};
  window.addEventListener('blur', () => counts.blur++);
  // CDP exposes pen via dispatchMouseEvent only. Also replay the Android pairing:
  // Chrome generates the entire trusted touch stream and performs native scrolling.
  // Change only the pointer type on its matching pointer events before dispatch to Wasm.
  for (const type of ['pointerdown','pointermove','pointercancel','pointerup','gotpointercapture','lostpointercapture']) {
    window.addEventListener(type, ev => {
      if (query.get('test') === 'stylus' && ev.pointerType === 'touch')
        Object.defineProperty(ev, 'pointerType', {value: 'pen'});
      if (!ev.isTrusted) counts.untrusted++;
      if (type === 'pointercancel') counts.cancel++;
      if (type === 'pointerdown') {
        counts.down++;
        if (ev.pointerType === 'pen') counts.pen++;
      }
    }, true);
  }
  mount(query.has('detach'), query.has('gestures'), query.get('test'));
  await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
})();
</script>`);

const { server, port } = await startStaticServer(output);
let chrome, cdp;
const send = (method, args = {}) => cdp.send(method, args);
const js = expression => evalJs(cdp, expression);
const point = (id, x, y) => ({ id, x, y, force: 1, radiusX: 2, radiusY: 2 });
const touch = (type, ...touchPoints) => send("Input.dispatchTouchEvent", { type: "touch" + type, touchPoints });
const pen = (type, x, y) => send("Input.dispatchMouseEvent", {
  type: "mouse" + type, x, y, pointerType: "pen", button: "left", buttons: type === "Released" ? 0 : 1, clickCount: 1,
});
const swipe = async move => {
  for (const d of [15, 40, 65, 95, 115]) {
    await move(d);
    await pause(32);
  }
};

async function run(test, detach, gestures) {
  const query = "test=" + test + (detach ? "&detach" : "") + (gestures ? "&gestures" : "");
  await navigateAndWait(cdp, "http://127.0.0.1:" + port + "/?" + query);
  await js("ready");
  const [a, b] = await js(`['first', 'other'].map(id => {
    const node = window.node(id);
    const r = node.getBoundingClientRect();
    const x = Math.floor(r.left + r.width / 2), y = Math.floor(r.top + r.height / 2);
    if (!node.contains(document.elementFromPoint(x, y))) throw Error('unreachable ' + id);
    return {x, y};
  })`);
  const first = (dy = 0) => point(11, a.x, a.y - dy);
  const other = (dy = 0) => point(12, test === "background" ? 395 : b.x, b.y - dy);
  const two = ["wobble", "swipe", "background"].includes(test);
  const cycles = test === "gc" ? 5 : 1;
  for (let cycle = 0; cycle < cycles; cycle++) {
    await js(`log.length = 0;
      for (const key in counts) counts[key] = 0;
      gone.push(new WeakRef(node('first')));
      node('first').addEventListener('touchmove', ev => {
        if (ev.isTrusted) counts.move++;
      }, {passive:true})`);
    if (test === "action") assert.equal(await js("action()"), "pan-x");
    if (test === "pen") {
      await pen("Pressed", a.x, a.y);
      await pen("Moved", a.x, a.y - 7);
      await pause(90);
      await touch("Start", other());
      await swipe(d => touch("Move", other(d)));
      await touch("End");
      await pen("Released", a.x, a.y - 7);
    } else {
      await touch("Start", first());
      if (test.startsWith("zero-")) {
        await pause(100);
        assert.deepEqual(await js("log"), []);
      } else if (test === "stylus") {
        await touch("Move", first(7));
        await pause(90);
      } else {
        await pause(test === "idle" ? 35 : test.startsWith("menu") ? 800 : 400);
      }
      if (test === "action") assert.equal(await js("action()"), "none");
      if (test !== "idle" && !test.startsWith("menu")) assert.equal(await js("!node('first')"), detach);
      if (test === "blur") {
        await js("document.querySelector('iframe').contentWindow.focus()");
        assert.ok(await js("counts.blur && document.activeElement.tagName === 'IFRAME'"));
      }
      if (two) {
        await touch("Start", first(), other());
        if (test === "wobble") {
          await touch("Move", first(), other(3));
          await swipe(d => touch("Move", first(d), other(3)));
        } else {
          await swipe(d => touch("Move", first(), other(d)));
        }
      } else if (test === "menu") {
        await touch("Move", first(12));
        await pause(40);
      } else if (test.startsWith("zero-drag-")) {
        const step = Number(test.split("-").at(-1));
        for (let i = 1; i <= 8; i++) {
          await touch("Move", first(i * step));
          await pause(16);
        }
      } else if (test === "teardown") {
        await js("unmount()");
      } else if (!["cancel", "menu-handle", "zero-tap"].includes(test)) {
        await swipe(d => touch("Move", first(d)));
      }
      await touch(["cancel", "teardown"].includes(test) ? "Cancel" : "End");
    }
    await pause(155);
    if (detach) await send("HeapProfiler.collectGarbage");
    const result = await js("({log,scrollY,counts,live:gone.filter(r=>r.deref()).length})");
    const { log, scrollY, counts, live } = result;
    console.log(query, cycle + 1, JSON.stringify(result));
    assert.equal(counts.untrusted, 0);
    assert.equal(counts.down, two || test === "pen" ? 2 : 1);
    if (test === "idle") {
      assert.ok(scrollY > 0);
      assert.equal(counts.cancel, 1);
      assert.deepEqual(log, []);
      continue;
    }
    const expected = {
      action: ["start", "write", "end"], menu: ["down", "cancel", "menu"], "menu-handle": ["menu"],
      "zero-tap": ["click"], cancel: ["start", "cancel"], teardown: ["start"],
    };
    assert.deepEqual(log, expected[test] ?? ["start", "end"]);
    assert.equal(scrollY, 0);
    if (!["cancel", "teardown"].includes(test)) assert.equal(counts.cancel, 0);
    if (test === "pen" || test === "stylus") assert.equal(counts.pen, 1);
    if (test === "stylus") assert.ok(counts.move > 0);
    if (test === "action") assert.equal(await js("action()"), "none");
    if (detach) assert.equal(live, 0);
  }
}

let failed = 0;
try {
  chrome = await launchHeadlessChrome(findChromeBinary());
  cdp = await connectFirstPage(chrome);
  cdp.on("Runtime.exceptionThrown", ({ exceptionDetails }) => {
    console.error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    failed++;
  });
  await send("Page.enable");
  await send("Runtime.enable");
  await setViewport(cdp, 420, 720, true);
  await send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  for (const gestures of [false, true]) {
    for (const detach of [false, true]) {
      const extra = detach
        ? ["gc", "cancel", "teardown"]
        : ["action", "menu", "menu-handle", "zero-tap", ...[3, 8, 9, 24].map(step => "zero-drag-" + step)];
      for (const test of ["stylus", "pen", "wobble", "swipe", "background", "blur", "idle", ...extra]) {
        try {
          await run(test, detach, gestures);
        } catch (error) {
          failed++;
          console.error("FAIL", { test, detach, gestures }, error.message);
        }
      }
    }
  }
} finally {
  cdp?.close();
  if (chrome) await stopChrome(chrome);
  server.close();
}
assert.equal(failed, 0, "Chrome drag regressions");
