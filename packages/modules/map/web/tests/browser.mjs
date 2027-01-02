// Run with the wasm-bindgen --target web output directory for the map_surface example.
import assert from "node:assert/strict";
import { resolve } from "node:path";
import {
  connectFirstPage, evalJs, findChromeBinary, launchHeadlessChrome, startStaticServer, stopChrome,
} from "../../../../../hosts/web-shell/e2e/cdp.mjs";

const {server, port} = await startStaticServer(resolve(process.argv[2]));
let chrome, cdp;
try {
  chrome = await launchHeadlessChrome(findChromeBinary(), ["--enable-unsafe-swiftshader"]);
  cdp = await connectFirstPage(chrome);
  await cdp.send("Page.enable");
  const ready = new Promise(done => cdp.on("Page.loadEventFired", done));
  await cdp.send("Page.navigate", {url: `http://127.0.0.1:${port}/map_surface.js`});
  await ready;
  const run = script => evalJs(cdp, script);
  await run(`
    document.body.innerHTML='<div id="app" style="width:800px;height:540px"></div>';
    import('./map_surface.js').then(async mod => {
      await mod.default();
      window.Fixture = mod.Fixture;
    })
  `);
  assert.equal(await run("!!window.maplibregl"), false);
  await run(`
    window.fixture = new Fixture();
    window.element = document.querySelector('nv-map');
    window.pin = document.querySelector('nv-map-marker');
    new Promise((resolve, reject) => {
      element.addEventListener('nv-native-component', e => {
        if (e.detail.name === 'idle') resolve(true);
      });
      setTimeout(() => reject(Error('Map did not become idle')), 30000);
    })
  `);
  const point = await run("pin.getBoundingClientRect().toJSON()");
  const frame = await run("element.getBoundingClientRect().toJSON()");
  assert.ok(Math.abs(point.x + point.width / 2 - frame.x - frame.width / 2) < 2);
  assert.ok(await run('element.shadowRoot.querySelector("#credit").innerText.includes("OpenStreetMap")'));
  for (const type of ["mousePressed","mouseReleased"]) {
    await cdp.send("Input.dispatchMouseEvent", {type, x:frame.x + 100, y:frame.y + 100, button:"left", clickCount:1});
  }
  assert.equal(await run("fixture.taps()"), 1);
  await run(`
    element.shadowRoot.querySelector('canvas').focus();
    window.moved = new Promise((resolve,reject) => {
      element.map.once('moveend', () => resolve(true));
      setTimeout(() => reject(Error('Keyboard pan did not finish')), 5000);
    });
    true
  `);
  for (const type of ["keyDown","keyUp"]) {
    await cdp.send("Input.dispatchKeyEvent", {type,key:"ArrowRight",code:"ArrowRight",windowsVirtualKeyCode:39});
  }
  await run("moved");
  assert.ok(await run("pin.getBoundingClientRect().x") < point.x - 10);
  await run("fixture.free()");
  assert.equal(await run('element.shadowRoot.querySelectorAll("canvas").length'), 0);
} finally {
  cdp?.close();
  if (chrome) await stopChrome(chrome);
  server.close();
}
