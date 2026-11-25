// NVE_DRAW1 painting: the exact CanvasRenderingContext2D call sequence of
// `canvas::paint_canvas_element` (fallback size, DPR clamp, every op, clip balancing).
import { test } from "node:test";
import assert from "node:assert/strict";
import { fixtures, hex, mount } from "./harness.mjs";

const sc = fixtures.scenarios.find((s) => s.name == "canvas_draw_lists");
const log = (el) => el.ctx?.log ?? [];

test("full draw list paints every op like paint_canvas_element", () => {
  const m = mount();
  m.apply(hex(sc.frames[0]));
  const c = m.dom.nodes.get(2);
  assert.equal(c.width, 128); // 64 CSS px fallback (Points layout) x DPR 2
  assert.equal(c.height, 64);
  const q = ["quadraticCurveTo"];
  assert.deepEqual(log(c), [
    ["setTransform", 2, 0, 0, 2, 0, 0], ["clearRect", 0, 0, 64, 32],
    ["clearRect", 0, 0, 64, 32], ["=fillStyle", "rgba(10,20,30,1)"], ["fillRect", 0, 0, 64, 32],
    ["=fillStyle", "rgba(255,0,0,0.502)"], ["fillRect", 1, 2, 30, 40],
    ["=fillStyle", "rgba(0,255,0,1)"], ["beginPath"], ["moveTo", 13, 6], ["lineTo", 47, 6], [...q, 55, 6, 55, 14], ["lineTo", 55, 18],
    [...q, 55, 26, 47, 26], ["lineTo", 13, 26], [...q, 5, 26, 5, 18], ["lineTo", 5, 14], [...q, 5, 6, 13, 6], ["closePath"], ["fill"],
    ["beginPath"], ["arc", 25, 25, 10.5, 0, 2 * Math.PI], ["=fillStyle", "rgba(0,0,255,1)"], ["fill"],
    ["beginPath"], ["moveTo", 0, 0], ["lineTo", 100, 50], ["=strokeStyle", "rgba(1,2,3,1)"], ["=lineWidth", 2], ["=lineCap", "round"], ["stroke"],
    ["beginPath"], ["moveTo", 0, 10], ["lineTo", 10, 0], ["lineTo", 20, 10], ["=strokeStyle", "rgba(9,9,9,1)"], ["=lineWidth", 1.5], ["=lineCap", "round"], ["=lineJoin", "round"], ["stroke"],
    ["save"], ["beginPath"], ["rect", 0, 0, 64, 32], ["clip"],
    ["restore"], // transparent FillRect inside the clip draws nothing
  ]);
});

test("invalid, empty or absent lists only clear; non-canvas nodes never paint", () => {
  const m = mount();
  m.apply(hex(sc.frames[0]));
  for (const id of [5, 6, 7, 8, 9]) assert.deepEqual(log(m.dom.nodes.get(id)), [["setTransform", 2, 0, 0, 2, 0, 0], ["clearRect", 0, 0, 320, 72]], `canvas ${id}`);
  assert.equal(m.dom.nodes.get(10).getContext, undefined); // a View: no canvas surface at all
  // A list that becomes valid repaints at the element's measured size; Null clears.
  const c5 = m.dom.nodes.get(5), c2 = m.dom.nodes.get(2);
  c5.rect = { width: 100.4, height: 50 };
  m.doc.defaultView.devicePixelRatio = 9; // clamped to 4
  c5.ctx.log.length = c2.ctx.log.length = 0;
  m.apply(hex(sc.frames[1]));
  assert.equal(c5.width, 402);
  assert.equal(c5.height, 200);
  assert.deepEqual(c5.ctx.log.slice(0, 2), [["setTransform", 4, 0, 0, 4, 0, 0], ["clearRect", 0, 0, 100.4, 50]]);
  assert.ok(c5.ctx.log.length > 10);
  assert.deepEqual(c2.ctx.log, [["setTransform", 4, 0, 0, 4, 0, 0], ["clearRect", 0, 0, 64, 32]]);
});

test("skip and clamp branches: zero sizes, alpha 0, radius clamp, short polylines, clip balance", () => {
  const m = mount();
  m.apply(hex(sc.frames[0]));
  const red = ["=fillStyle", "rgba(255,0,0,1)"], q = "quadraticCurveTo";
  assert.deepEqual(log(m.dom.nodes.get(11)), [
    ["setTransform", 2, 0, 0, 2, 0, 0], ["clearRect", 0, 0, 320, 72],
    red, ["fillRect", 1, 2, 10, 4], // radius 0
    red, ["beginPath"], ["moveTo", 2, 0], ["lineTo", 8, 0], [q, 10, 0, 10, 2], ["lineTo", 10, 2], [q, 10, 4, 8, 4], // radius 9 -> 2
    ["lineTo", 2, 4], [q, 0, 4, 0, 2], ["lineTo", 0, 2], [q, 0, 0, 2, 0], ["closePath"], ["fill"],
    ["save"], ["beginPath"], ["rect", 0, 0, 5, 5], ["clip"], ["save"], ["beginPath"], ["rect", 1, 1, 2, 2], ["clip"],
    ["restore"], ["clearRect", 0, 0, 320, 72], // transparent Clear: no fill
    ["restore"], // the clip left open is balanced at the end
  ]);
});

test("a canvas retagged by a semantic role is never painted", () => {
  const m = mount();
  m.apply(hex(fixtures.scenarios.find((s) => s.name == "prototype_and_reserved_keys").frames[0]));
  const nav = m.dom.nodes.get(5);
  assert.equal(nav.localName, "nav");
  assert.equal(nav.getContext, undefined);
  assert.ok(log(m.dom.nodes.get(4)).length > 10); // its sibling canvas still paints
});

test("non-finite or non-positive devicePixelRatio falls back to 1", () => {
  for (const dpr of [NaN, 0, -2, Infinity]) {
    const m = mount();
    m.doc.defaultView.devicePixelRatio = dpr;
    m.apply(hex(sc.frames[0]));
    assert.equal(m.dom.nodes.get(2).width, 64, `dpr ${dpr}`);
  }
});
