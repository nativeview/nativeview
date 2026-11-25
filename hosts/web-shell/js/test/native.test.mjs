// NativeView adapters (nve_native_view.js) vs `nve_backend_web::native_view`: safety-policy and
// decoder verdicts, and DispatchCommand effects against the mirror's `NativeViewNodeState`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { decodeCommand, decodeProps, safeAttr, safeUrl, webTag } from "../nve_native_view.js";
import { fixtures, hex, mount } from "./harness.mjs";

const { native } = fixtures;

test("URL, attribute and tag policy verdicts match the backend", () => {
  for (const [url, ok] of native.policy.urls) assert.equal(safeUrl(url), ok, JSON.stringify(url));
  for (const [name, value, ok] of native.policy.attrs) assert.equal(safeAttr(name, value), ok, JSON.stringify([name, value]));
  for (const [tag, out] of native.policy.tags) assert.equal(webTag(tag), out, JSON.stringify(tag));
});

const verdict = (decode, b, pick) => { try { return pick(decode(b)); } catch (e) { if (e !== 0) throw e; return null; } };
test("NVNP / NVNC decoders: same verdict as NativePropDecoder / NativeCommandDecoder on prefixes and mutations", () => {
  let ok = 0;
  for (const [h, want] of native.fuzz.props) ok += !!want, assert.equal(verdict(decodeProps, hex(h), () => true), want, h);
  for (const [h, want] of native.fuzz.commands) ok += want !== null, assert.equal(verdict(decodeCommand, hex(h), ([op]) => op), want, h);
  assert.ok(ok >= 8 && ok < native.fuzz.props.length + native.fuzz.commands.length);
});

test("commands drive the iframe/video exactly like the mirror's native view state", () => {
  const m = mount(), { frames, states } = native.commands;
  m.apply(hex(frames[0]));
  const spy = new Map();
  for (const id of [30, 31]) {
    const s = { reload: 0, back: 0, forward: 0 };
    m.dom.nodes.get(id).contentWindow = { location: { reload: () => s.reload++ }, history: { back: () => s.back++, forward: () => s.forward++ } };
    spy.set(id, s);
  }
  const video = m.dom.nodes.get(32), v = { playing: false };
  Object.assign(video, { play: () => ((v.playing = true), Promise.reject(new Error("autoplay blocked"))), pause: () => (v.playing = false) });
  states.forEach((want, i) => {
    if (i) m.apply(hex(frames[i]));
    for (const id of [30, 31]) {
      const el = m.dom.nodes.get(id), s = spy.get(id), w = want[id];
      assert.equal(el.localName, "iframe");
      assert.equal(el.getAttribute("src"), w.url, `frame ${i} node ${id} src`);
      assert.deepEqual([s.reload, s.back, s.forward], [w.reload, w.back, w.forward], `frame ${i} node ${id} history`);
    }
    const w = want[32];
    assert.equal(v.playing, w.playing, `frame ${i} playing`);
    assert.equal(Math.round((video.currentTime ?? 0) * 1000), w.position, `frame ${i} position`);
    assert.equal(video.volume ?? 1, w.volume, `frame ${i} volume`);
  });
});

test("web.svg is created in the SVG namespace and leaves it when its tag becomes invalid", () => {
  const m = mount();
  m.apply(hex(fixtures.scenarios.find((s) => s.name == "native_views").frames[0]));
  const svg = m.dom.nodes.get(9);
  assert.equal(svg.namespaceURI, "http://www.w3.org/2000/svg");
  m.apply(hex(fixtures.scenarios.find((s) => s.name == "native_views").frames[1]));
  assert.equal(m.dom.nodes.get(9).localName, "div");
  assert.equal(m.dom.nodes.get(9).namespaceURI, undefined);
});
