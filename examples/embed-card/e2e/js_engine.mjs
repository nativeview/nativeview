// The embed card on the JavaScript engine: Chrome without a JIT, so without WebAssembly (Safari's
// Lockdown Mode), driving what a host page uses: props, events, commands and presses.
//
//   node examples/embed-card/e2e/js_engine.mjs <dir with shim.*.js and embed_card.*.js>
//
// `packages/tools/web-pack/tests/js_engine_app.rs` builds the bundle and runs this.

import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";

import {
  connectFirstPage, evalJs, findChromeBinary, launchHeadlessChrome, startStaticServer, stopChrome,
} from "../../../hosts/web-shell/e2e/cdp.mjs";
import { BinReader, BinTag, BinWriter } from "../../../packages/core/host-ts/src/codec/bin.ts";

const assets = path.resolve(process.argv[2]);
const scripts = fs.readdirSync(assets).filter((name) => name.endsWith(".js"));
const shim = scripts.find((name) => name.startsWith("shim."));
const app = scripts.find((name) => name.startsWith("embed_card."));
assert.ok(shim && app, `no JS bundle in ${assets}: ${scripts}`);

fs.writeFileSync(path.join(assets, "index.html"), `<!doctype html><meta charset="utf-8">
<div id="card" style="width:360px;height:300px"></div>
<script>window.errors = []; addEventListener("error", (e) => errors.push(e.message));</script>
<script src="${shim}"></script><script src="${app}"></script>
<script type="module">
  const mod = globalThis.__rt.initWbg();
  window.events = [];
  window.card = mod.mount_nv_component("EmbedCard", document.getElementById("card"), new Uint8Array(0),
    (name, payload) => events.push([name, [...payload]]), undefined);
  window.settle = () => new Promise((done) => requestAnimationFrame(() => setTimeout(done)));
  window.pressText = async (text) => {
    const leaf = [...document.querySelectorAll("#card *")].find((el) => !el.children.length && el.textContent === text);
    if (!leaf) throw new Error("no element reads " + text);
    const { x, y, width, height } = leaf.getBoundingClientRect();
    const at = { bubbles: true, cancelable: true, composed: true, pointerId: 1, isPrimary: true, button: 0,
      clientX: x + width / 2, clientY: y + height / 2 };
    leaf.dispatchEvent(new PointerEvent("pointerdown", { ...at, buttons: 1 }));
    leaf.dispatchEvent(new PointerEvent("pointerup", at));
    leaf.dispatchEvent(new MouseEvent("click", at));
    await settle();
  };
  window.state = () => ({
    text: document.getElementById("card").innerText.split("\\n"),
    background: getComputedStyle(document.querySelector('[data-testid="embed-card-root"]')).backgroundColor,
    icon: document.querySelectorAll("#card svg").length,
    events: events.splice(0),
    errors,
  });
  window.ready = true;
</script>`);

function encodeProps({ title, count, tone, tags, badge }) {
  const w = new BinWriter();
  const props = w.beginMap(5);
  w.writeMapKey("title"); w.writeStr(title);
  w.writeMapKey("count"); w.writeI64(BigInt(count));
  w.writeMapKey("tone"); w.writeI64(BigInt(tone));
  w.writeMapKey("tags");
  const list = w.beginArray(tags.length);
  for (const tag of tags) w.writeStr(tag);
  w.end(list);
  w.writeMapKey("badge");
  const entry = w.beginMap(2);
  w.writeMapKey("label"); w.writeStr(badge.label);
  w.writeMapKey("highlighted"); w.writeBool(badge.highlighted);
  w.end(entry);
  w.end(props);
  return JSON.stringify([...w.toBytes()]);
}

function decode(reader) {
  switch (reader.peekTag()) {
    case BinTag.I64: return Number(reader.readI64());
    case BinTag.Str: return reader.readStr();
    case BinTag.Array: return Array.from({ length: reader.beginArray() }, () => decode(reader));
    case BinTag.Map:
      return Object.fromEntries(Array.from({ length: reader.beginMap() }, () => [reader.readMapKey(), decode(reader)]));
    default: throw new Error(`unexpected tag ${reader.peekTag()}`);
  }
}

const { server, port } = await startStaticServer(assets);
let chrome;
try {
  chrome = await launchHeadlessChrome(findChromeBinary(), ["--js-flags=--jitless"]);
  const cdp = await connectFirstPage(chrome);
  await cdp.send("Page.enable");
  const loaded = new Promise((done) => cdp.on("Page.loadEventFired", done));
  await cdp.send("Page.navigate", { url: `http://127.0.0.1:${port}/` });
  await loaded;

  const after = async (action) => {
    const state = await evalJs(cdp, `(async () => { ${action}; await settle(); return state(); })()`);
    assert.deepEqual(state.errors, []);
    return { ...state, events: state.events.map(([name, bytes]) => [name, decode(new BinReader(Uint8Array.from(bytes)))]) };
  };
  const shows = (state, ...lines) => {
    for (const line of lines) assert.ok(state.text.includes(line), `"${line}" is not in ${JSON.stringify(state.text)}`);
  };

  assert.equal(await evalJs(cdp, "typeof WebAssembly"), "undefined");
  assert.deepEqual(await evalJs(cdp, "errors"), []);
  assert.equal(await evalJs(cdp, "window.ready"), true, "the card did not mount");

  const mounted = await after("");
  shows(mounted, "Embedded NV Card", "Count: 0", "Tap a tag or increment");
  assert.equal(mounted.icon, 1);
  assert.deepEqual(mounted.events, []);

  // Props reach the mounted card: text, a palette, a list and an optional struct.
  const props = { title: "Größe ✓", count: 7, tone: 1, tags: ["mobile", "rust"], badge: { label: "LIVE", highlighted: true } };
  const updated = await after(`card.set_props_binary(new Uint8Array(${encodeProps(props)}))`);
  shows(updated, "Größe ✓", "Count: 7", "LIVE", "#mobile", "#rust");
  assert.notEqual(updated.background, mounted.background);
  assert.deepEqual(updated.events, []);

  // Each press updates the card and is reported to the host once, every time.
  for (const count of [8, 9, 10]) {
    const pressed = await after('await pressText("+1 Increment")');
    shows(pressed, `Count: ${count}`);
    assert.deepEqual(pressed.events, [["on_increment", { new_count: count, source: "button" }]]);
  }
  const selected = await after('await pressText("#rust")');
  shows(selected, "Selected: rust");
  assert.deepEqual(selected.events, [["on_tag_select", { index: 1, tag: "rust" }]]);

  // A command reaches Rust with its name, and an unknown one changes nothing.
  const reset = await after('card.dispatch_command_binary("reset_count", new Uint8Array(0))');
  shows(reset, "Count: 0", "Selected: rust");
  assert.deepEqual(reset.events, [["on_increment", { new_count: 0, source: "reset" }]]);
  const unknown = await after('card.dispatch_command_binary("nope", new Uint8Array(0))');
  shows(unknown, "Count: 0");
  assert.deepEqual(unknown.events, []);

  // Changed props again, with items removed from the list.
  const shrunk = await after(`card.set_props_binary(new Uint8Array(${encodeProps({ ...props, title: "Next", count: 3, tags: ["rust"] })}))`);
  shows(shrunk, "Next", "Count: 3", "#rust");
  assert.ok(!shrunk.text.includes("#mobile"), "a removed tag is still shown");

  // A freed card is inert: its element stays for the host to remove, and presses do nothing.
  const freed = await after('card.free(); await pressText("+1 Increment")');
  shows(freed, "Count: 3");
  assert.deepEqual(freed.events, []);
  console.log("embed-card on the JS engine: all assertions passed");
} finally {
  await stopChrome(chrome);
  server.close();
}
