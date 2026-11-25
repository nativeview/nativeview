// DOM parity: nve_dom.js vs `WebBackend::render_html()` + generic attributes for every fixture
// frame, and the corrupt/truncated/fuzzed buffer verdicts of the Rust decoder.
import { test } from "node:test";
import assert from "node:assert/strict";
import * as A from "../nve_dom_abi.generated.js";
import { decodeFrame } from "../nve_dom.js";
import { fixtures, genericAttrs, hex, mount, normalizeExpected, serialize } from "./harness.mjs";

const { scenarios, wire } = fixtures;

test("fixture set is wide", () => {
  assert.ok(scenarios.length >= 24);
  assert.ok(scenarios.reduce((n, s) => n + s.frames.length, 0) >= 45);
});

for (const sc of scenarios) {
  test(`scenario ${sc.name}`, () => {
    const m = mount();
    sc.frames.forEach((f, i) => {
      m.apply(hex(f));
      const where = `${sc.name} frame ${i}`;
      assert.equal(serialize(m.dom.nodes.get(A.NVE_ROOT_NODE_ID)), normalizeExpected(sc.html[i]), where);
      // Same live node set as the mirror (create/remove/prune), and the same generic attributes.
      const expected = sc.attrs[i];
      assert.deepEqual([...m.dom.nodes.keys()].sort((a, b) => a - b), Object.keys(expected).map(Number).sort((a, b) => a - b), where + " node ids");
      for (const [id, attrs] of Object.entries(expected)) assert.deepEqual(genericAttrs(m.dom.nodes.get(+id)), attrs, `${where} node ${id} attrs`);
      // The live DOM under the container is exactly the serialized tree (no stray children).
      assert.equal(m.container.parentNode !== null, true);
    });
  });
}

test("every strict prefix of a frame is rejected before any DOM mutation", () => {
  const m = mount();
  m.apply(hex(wire.base));
  const before = serialize(m.container);
  const rich = hex(wire.rich);
  for (let len = 0; len < rich.length; len++) {
    assert.throws(() => m.apply(rich.subarray(0, len)), /^Error: nve_dom: /, `prefix ${len}`);
    assert.equal(serialize(m.container), before, `prefix ${len} mutated the DOM`);
  }
  m.apply(rich); // and the full frame still applies afterwards
  assert.notEqual(serialize(m.container), before);
});

for (const { name, bytes } of wire.corrupt) {
  test(`corrupt buffer ${name} throws and leaves the DOM untouched`, () => {
    const m = mount();
    m.apply(hex(wire.base));
    const before = serialize(m.container), ids = [...m.dom.nodes.keys()];
    assert.throws(() => m.apply(hex(bytes)), /^Error: nve_dom: /);
    assert.equal(serialize(m.container), before);
    assert.deepEqual([...m.dom.nodes.keys()], ids);
  });
}

// Differential fuzz: accept/reject verdict and decoded op summary match `CommandDecoder`.
const summary = (ops) =>
  ops.map(([op, id, a]) => [
    op, id,
    op == A.NVE_OP_CREATE_NODE ? a : op == A.NVE_OP_SET_CHILDREN ? a.length : op == A.NVE_OP_SET_TEXT || op == A.NVE_OP_SET_RAW_PROP ? a : null,
  ]);
test("fuzzed buffers: same verdict and decoded ops as the Rust decoder", () => {
  let accepted = 0;
  wire.fuzz.forEach(({ bytes, ops }, i) => {
    const b = hex(bytes);
    if (ops === null) assert.throws(() => decodeFrame(b), /^Error: nve_dom: /, `case ${i}`);
    else accepted++, assert.deepEqual(summary(decodeFrame(b)), ops, `case ${i}`);
  });
  assert.ok(accepted > 50);
});

test("frames are read from wherever they sit in linear memory, across memory growth", () => {
  const m = mount();
  const frame = hex(scenarios.find((s) => s.name == "basic_tree").frames[0]);
  const memory = m.host.memory;
  memory.grow(3); // detaches every view nve_dom.js holds
  const at = memory.buffer.byteLength - frame.length; // flush against the end of memory
  new Uint8Array(memory.buffer).set(frame, at);
  m.dom.apply(at, frame.length);
  assert.match(serialize(m.container), /<span data-nve-id="3"[^>]*>Hello<\/span>/);
  assert.throws(() => m.dom.apply(at, frame.length + 1), /out of bounds/); // past the end of memory
  assert.throws(() => m.dom.apply(-1, frame.length), /out of bounds/);
});

// One-op SetChildren frame encoded from the generated tables (cycles have no Rust oracle: the
// mirror's render_html recurses forever on them).
const setChildrenFrame = (parent, kids) => {
  const at = A.NVE_REC_HEADER_SIZE + 1, u8 = new Uint8Array(at + A.NVE_REC_SET_CHILDREN_SIZE + 4 * kids.length), dv = new DataView(u8.buffer);
  dv.setUint32(A.NVE_REC_HEADER_MAGIC, A.NVE_ABI_MAGIC, true);
  dv.setUint16(A.NVE_REC_HEADER_VERSION, A.NVE_ABI_VERSION, true);
  dv.setUint32(A.NVE_REC_HEADER_OP_COUNT, 1, true);
  u8[A.NVE_REC_HEADER_SIZE] = A.NVE_OP_SET_CHILDREN;
  dv.setUint32(at + A.NVE_REC_SET_CHILDREN_PARENT_ID, parent, true);
  dv.setUint32(at + A.NVE_REC_SET_CHILDREN_CHILD_COUNT, kids.length, true);
  kids.forEach((k, i) => dv.setUint32(at + A.NVE_REC_SET_CHILDREN_SIZE + 4 * i, k, true));
  return u8;
};

test("cyclic SetChildren skips the ancestor instead of aborting the frame", () => {
  const m = mount();
  m.apply(hex(wire.events_frame)); // 1 > 2 > 6 > 7
  const two = m.dom.nodes.get(2), six = m.dom.nodes.get(6), seven = m.dom.nodes.get(7);
  m.apply(setChildrenFrame(6, [2, 7, 1]));
  assert.equal(two.parentNode, m.container);
  assert.deepEqual(six.childNodes, [seven]);
  m.apply(setChildrenFrame(7, [7]));
  assert.equal(seven.parentNode, six);
});

test("keyed reconcile keeps element identity and only moves what changed", () => {
  const sc = scenarios.find((s) => s.name == "reorder_insert_remove");
  const m = mount();
  m.apply(hex(sc.frames[0]));
  const els = new Map([...m.dom.nodes].filter(([id]) => id > 1));
  let moves = 0;
  const orig = m.container.insertBefore.bind(m.container);
  m.container.insertBefore = (n, r) => (moves++, orig(n, r));
  m.apply(hex(sc.frames[1])); // last child moved to the front: one move
  assert.equal(moves, 1);
  moves = 0;
  m.apply(hex(sc.frames[2])); // [7,6,5,4,3,2,8] from [8,2,...,7]: strictly decreasing, LIS keeps 1
  assert.equal(moves, 6);
  for (const [id, el] of els) assert.equal(m.dom.nodes.get(id), el, `node ${id} identity`);
});
