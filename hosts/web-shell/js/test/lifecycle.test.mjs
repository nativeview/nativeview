// Node lifecycle and attribute ownership cases without a `render_html()` oracle: multi-parent
// removal with id recycling (mirror node sets), generic vs derived attribute collisions, cycles,
// root misuse, 100k+ child lists and host pointer validation.
import { test } from "node:test";
import assert from "node:assert/strict";
import * as A from "../nve_dom_abi.generated.js";
import { encodeFrame, fixtures, hex, mount } from "./harness.mjs";

const { wire } = fixtures;
const ids = (m) => [...m.dom.nodes.keys()].sort((a, b) => a - b);
const attrs = (el) => Object.fromEntries(el.attributes.filter((a) => a.name != "style").map((a) => [a.name, a.value]));

test("RemoveNode drops the id from every parent's list; recycled ids prune like the mirror", () => {
  const m = mount();
  wire.lifecycle.frames.forEach((f, i) => {
    m.apply(hex(f));
    assert.deepEqual(ids(m), wire.lifecycle.ids[i], `frame ${i}`);
  });
  // [2, 3, 2, 5] places 2 once (the mirror prints it twice), then 3 moves under 2.
  const id = (el) => +el.getAttribute("data-nve-id");
  assert.deepEqual(m.container.childNodes.map(id), [2, 5]);
  assert.deepEqual(m.dom.nodes.get(2).childNodes.map(id), [3]);
});

test("derived attributes change only their own key's attributes; generic ones survive", () => {
  const m = mount();
  const [f1, f2, f3] = wire.collisions.map(hex);
  const el = (id) => m.dom.nodes.get(id);
  m.apply(f1);
  assert.deepEqual(attrs(el(2)), { "data-nve-id": "2", "aria-label": "Close", role: "dialog", title: "t" });
  assert.deepEqual(attrs(el(3)), { "data-nve-id": "3", type: "email" });
  m.apply(f2);
  assert.deepEqual(attrs(el(2)), {
    "data-nve-id": "2", "aria-label": "Close", role: "dialog", title: "t", disabled: "", "aria-disabled": "true", "aria-description": "h",
  });
  assert.deepEqual(attrs(el(3)), { "data-nve-id": "3", type: "email", "aria-label": "Email" });
  m.apply(f3);
  assert.equal(el(2).localName, "main"); // retagged, attributes carried over
  assert.deepEqual(attrs(el(2)), { "data-nve-id": "2", "aria-label": "Close", role: "main", title: "t", "aria-description": "h" });
  assert.deepEqual(attrs(el(3)), { "data-nve-id": "3", type: "password", "aria-label": "Email" });
});

test("cyclic SetChildren skips the ancestor instead of aborting the frame", () => {
  const m = mount();
  m.apply(hex(wire.events_frame)); // 1 > 2 > 6 > 7
  const two = m.dom.nodes.get(2), six = m.dom.nodes.get(6), seven = m.dom.nodes.get(7);
  m.apply(encodeFrame([["children", 6, [2, 7, 1]], ["raw", 7, "title", "still applied"]]));
  assert.equal(two.parentNode, m.container);
  assert.deepEqual(six.childNodes, [seven]);
  assert.equal(seven.getAttribute("title"), "still applied");
  m.apply(encodeFrame([["children", 7, [7]]]));
  assert.equal(seven.parentNode, six);
});

test("the root container is never replaced, removed, retagged or re-parented", () => {
  const m = mount();
  m.apply(encodeFrame([
    ["create", 1, A.NVE_COMP_VIEW], ["raw", 1, "accessibilityRole", "main"], ["create", 2, A.NVE_COMP_VIEW],
    ["children", 1, [2]], ["children", 2, [1]], ["remove", 1],
  ]));
  assert.equal(m.dom.nodes.get(1), m.container);
  assert.equal(m.container.localName, "div");
  assert.equal(m.container.parentNode, m.doc.body);
  assert.equal(m.container.getAttribute("role"), "main");
  assert.deepEqual(m.container.childNodes, [m.dom.nodes.get(2)]);
});

test("100k+ child lists: prune and retag without argument spreads", () => {
  const m = mount();
  const many = Array.from({ length: 200_000 }, (_, i) => 100_000 + i); // ids never created
  m.apply(encodeFrame([["create", 2, A.NVE_COMP_VIEW], ["children", 1, [2, ...many]]]));
  m.apply(encodeFrame([["create", 3, A.NVE_COMP_VIEW], ["create", 3, A.NVE_COMP_VIEW]])); // replace -> prune walks 200k ids
  assert.deepEqual(ids(m), [1, 2]);
  const two = m.dom.nodes.get(2);
  for (let i = 0; i < 150_000; i++) two.appendChild(m.doc.createElement("i"));
  m.apply(encodeFrame([["raw", 2, "accessibilityRole", "main"]]));
  const main = m.dom.nodes.get(2);
  assert.equal(main.localName, "main");
  assert.equal(main.childNodes.length, 150_000);
  assert.equal(two.childNodes.length, 0);
});

test("apply rejects non-integer pointers and reads i32-negative pointers as unsigned", () => {
  const m = mount();
  for (const [p, l] of [[NaN, 24], [undefined, 24], [0, 1.5], ["0", 24]]) assert.throws(() => m.dom.apply(p, l), /out of bounds/);
  assert.throws(() => m.dom.apply(-8, 24), /out of bounds/); // 0xFFFFFFF8: past the end of memory
});
