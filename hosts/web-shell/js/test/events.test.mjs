// EventRing parity: DOM events delegated by nve_dom.js must produce byte-identical
// `nve_abi::encode_events` rings to the Rust fixtures (`RootEventDelegator` semantics).
import { test, beforeEach } from "node:test";
import assert from "node:assert/strict";
import { createDom } from "../nve_dom.js";
import { FakeEvent, makeDocument } from "./fake_dom.mjs";
import { fixtures, hex, makeHost, mount, toHex } from "./harness.mjs";

const { wire } = fixtures;
const ring = Object.fromEntries(wire.events.map((e) => [e.name, e]));
let now = 1500.25;
Object.defineProperty(performance, "now", { value: () => now, configurable: true });

let m;
beforeEach(() => {
  now = 1500.25;
  m = mount();
  m.apply(hex(wire.events_frame));
});
const el = (id) => m.dom.nodes.get(id);
const fire = (target, type, init) => m.doc.dispatch(target, new FakeEvent(type, init));
// Runs `act` and asserts it dispatched exactly the rings named (in order).
const expectRings = (names, act) => {
  m.host.rings.length = 0;
  const out = act();
  assert.deepEqual(m.host.rings.map(toHex), names.map((n) => ring[n].hex));
  return out;
};

test("click: nearest PRESS ancestor, payload clientX/clientY truncated like web-sys i32", () => {
  expectRings(["click_nested"], () => fire(el(7), "click", { clientX: 10.5, clientY: 20.25 }));
  expectRings(["click_ancestor"], () => fire(el(9), "click", { clientX: 1.9, clientY: 2.99 }));
});

test("click: disabled pressable and unmasked root emit nothing", () => {
  expectRings([], () => fire(el(8), "click", { clientX: 1, clientY: 1 }));
  expectRings([], () => fire(m.container, "click", { clientX: 1, clientY: 1 }));
});

test("input: TEXT_CHANGE node value, suppressed during IME composition", () => {
  el(5).value = "héllo 🌍";
  expectRings(["input_text"], () => fire(el(5), "input"));
  expectRings([], () => {
    fire(el(5), "compositionstart");
    el(5).value = "日本";
    fire(el(5), "input");
    fire(el(5), "keydown", { key: "Enter", isComposing: true }); // composing: no submit, no NK1
  });
  el(5).value = "日本語";
  expectRings(["ime_commit"], () => fire(el(5), "compositionend"));
});

test("keydown Enter on an input submits once (stopPropagation keeps the global listener out)", () => {
  el(5).value = "typed ✓";
  const ev = expectRings(["submit"], () => fire(el(5), "keydown", { key: "Enter" }));
  assert.ok(ev.defaultPrevented);
  expectRings([], () => fire(el(5), "keydown", { key: "Enter", isComposing: true }));
  expectRings([], () => fire(el(5), "keydown", { key: "Enter", keyCode: 229 }));
});

test("global NK1 keydown shortcuts", () => {
  const body = m.doc.body;
  const ev = expectRings(["keydown_cmd_k"], () => fire(body, "keydown", { key: "k", metaKey: true }));
  assert.ok(ev.defaultPrevented);
  expectRings(["keydown_ctrl_shift_upper_k"], () => fire(body, "keydown", { key: "K", ctrlKey: true, shiftKey: true }));
  expectRings(["keydown_arrow_alt_shift"], () => fire(body, "keydown", { key: "ArrowDown", altKey: true, shiftKey: true }));
  expectRings(["keydown_escape"], () => fire(body, "keydown", { key: "Escape" }));
  expectRings(["keydown_enter_global"], () => fire(body, "keydown", { key: "Enter" }));
  expectRings([], () => {
    fire(body, "keydown", { key: "a" });
    fire(body, "keydown", { key: "k" });
    fire(body, "keydown", { key: "\u212a", metaKey: true }); // Kelvin sign is not ASCII "k"
    fire(body, "keydown", { key: "ArrowUp", isComposing: true });
    fire(body, "keydown", { key: "Escape", keyCode: 229 });
  });
});

test("focus/blur: inputs always, other nodes by FOCUS/BLUR mask on the nearest ancestor", () => {
  expectRings(["focus_input"], () => el(5).focus());
  expectRings(["blur_input"], () => fire(el(5), "focusout"));
  expectRings(["focus_ancestor"], () => fire(el(9), "focusin"));
  expectRings(["blur_masked_view"], () => fire(el(10), "focusout"));
  expectRings([], () => fire(el(9), "focusout"));
});

test("scroll: only the scrolled node itself (ScrollView or SCROLL mask)", () => {
  Object.assign(el(4), { scrollLeft: 0, scrollTop: 120.5, scrollWidth: 300, scrollHeight: 900 });
  expectRings(["scroll"], () => fire(el(4), "scroll", { bubbles: false }));
  expectRings([], () => fire(el(9), "scroll", { bubbles: false }));
  expectRings([], () => fire(el(2), "scroll", { bubbles: false }));
});

test("blur raised while a frame removes the focused input is dispatched after the frame", () => {
  el(5).focus();
  let textAtDispatch;
  m.host.onDispatch = () => (textAtDispatch = el(7).textContent);
  expectRings(["blur_during_apply"], () => m.apply(hex(wire.remove_input_frame)));
  assert.equal(textAtDispatch, "after"); // the frame's last op already ran
  assert.equal(m.dom.nodes.has(5), false);
});

test("u64 timestamps above 2^32 µs", () => {
  now = 5000000.5;
  expectRings(["big_timestamp"], () => el(5).focus());
});

const tuples = (events) =>
  events.map(({ node, kind, tag, payload }) => [node, kind, tag, ...payload.map((p, i) => (tag == 5 && i == 1 ? hex(p) : p))]);

test("host-sent events: every payload kind in one ring, surface from the last frame header", () => {
  m.apply(hex(wire.surface7_frame));
  expectRings(["send_all_payloads"], () => m.dom.send(tuples(ring.send_all_payloads.events)));
});

test("EventRing is written after the host grows memory in events()", () => {
  const { container } = makeDocument();
  const host = makeHost({ growOnEvents: true });
  const dom = createDom(container, host);
  for (let i = 0; i < 3; i++) dom.send(tuples(ring.focus_input.events));
  assert.equal(host.memory.buffer.byteLength, 4 * 65536);
  assert.deepEqual(host.rings.map(toHex), Array(3).fill(ring.focus_input.hex));
});

test("destroy() detaches every listener", () => {
  m.dom.destroy();
  expectRings([], () => {
    fire(el(7) ?? m.container, "click", { clientX: 1, clientY: 1 });
    fire(m.doc.body, "keydown", { key: "Escape" });
  });
});
