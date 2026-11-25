// Shared harness for the nve_dom.js parity suite: fixtures written by
// `cargo test -p nve-backend-web --test dom_parity`, a WebAssembly.Memory host, and a serializer
// reproducing `WebBackend::render_html()`'s format from the DOM.
import { readFileSync } from "node:fs";
import * as A from "../nve_dom_abi.generated.js";
import { createDom } from "../nve_dom.js";
import { makeDocument } from "./fake_dom.mjs";

const path = process.env.NVE_DOM_FIXTURES;
if (!path) throw new Error("NVE_DOM_FIXTURES is unset: run `cargo test -p nve-backend-web --test dom_parity` (it runs this suite)");
export const fixtures = JSON.parse(readFileSync(path, "utf8"));

export const hex = (s) => Uint8Array.from(s.match(/../g) ?? [], (b) => parseInt(b, 16));
export const toHex = (u8) => Array.from(u8, (b) => b.toString(16).padStart(2, "0")).join("");

export const FRAME_PTR = 4099; // unaligned on purpose
export const RING_PTR = 7;

// Host over a real WebAssembly.Memory: frames are copied in at FRAME_PTR, EventRings are reserved
// at RING_PTR (optionally growing memory first, which detaches every old view) and captured.
export function makeHost({ growOnEvents = false } = {}) {
  const memory = new WebAssembly.Memory({ initial: 1, maximum: 512 });
  const host = {
    memory,
    rings: [],
    dispatching: 0,
    onDispatch: null,
    events(cap) {
      if (growOnEvents) memory.grow(1);
      ensure(memory, RING_PTR + cap);
      return RING_PTR;
    },
    dispatch(len) {
      host.rings.push(new Uint8Array(memory.buffer, RING_PTR, len).slice());
      host.onDispatch?.();
    },
  };
  return host;
}

function ensure(memory, end) {
  const need = Math.ceil(end / 65536) - memory.buffer.byteLength / 65536;
  if (need > 0) memory.grow(need);
}

export function mount() {
  const { doc, container } = makeDocument();
  const host = makeHost();
  const dom = createDom(container, host);
  const apply = (bytes) => {
    ensure(host.memory, FRAME_PTR + bytes.length);
    new Uint8Array(host.memory.buffer).set(bytes, FRAME_PTR);
    dom.apply(FRAME_PTR, bytes.length);
  };
  return { doc, container, host, dom, apply };
}

const esc = (s) => s.replace(/[&"<>]/g, (c) => ({ "&": "&amp;", '"': "&quot;", "<": "&lt;", ">": "&gt;" })[c]);
const escText = (s) => s.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
const BARE = new Set(["disabled", "readonly", "autoplay", "muted", "loop", "controls", "playsinline"]);
// `fmt_html_into` attribute order and the component kinds it prints them for.
const ORDER = [
  ["src", A.NVE_COMP_IMAGE], ["alt", A.NVE_COMP_IMAGE], ["data-nve-draw-ops", A.NVE_COMP_SKIA_CANVAS],
  ["aria-label"], ["role"], ["aria-description"], ["disabled"], ["aria-disabled"], ["type", A.NVE_COMP_TEXT_INPUT], ["readonly"],
];
// Native view attributes (`write_native_view_html_attrs`) come first, in the order applied.
const printed = (el) => {
  const nv = el.n.nv?.applied ?? [];
  return [...nv, ...ORDER.filter(([name, kind]) => (kind === undefined || el.n.kind == kind) && el.hasAttribute(name) && !nv.includes(name)).map(([n]) => n)];
};
const attr = (el, name) => (BARE.has(name) && el.getAttribute(name) === "" ? " " + name : " " + name + '="' + esc(el.getAttribute(name)) + '"');

const VOID = new Set(["img", "input", "br", "hr", "meta", "link"]);

// `render_html()` format: data-nve-id, mapped attributes in fixed order, inline style, text,
// children; `<pre>` semantic tags serialize their `<code>` wrapper's content (the mirror has none).
export function serialize(el) {
  if (!el) return "";
  let s = "<" + el.localName + ' data-nve-id="' + el.getAttribute("data-nve-id") + '"';
  for (const name of printed(el)) s += attr(el, name);
  s += ' style="' + esc(el.style.cssText) + '">';
  if (VOID.has(el.localName)) return s; // no text, children or end tag
  for (const c of (el.n.wrap ? el.firstChild : el).childNodes) s += c.nodeType == 3 ? escText(c.data) : serialize(c);
  return s + "</" + el.localName + ">";
}

// Every attribute not printed by `serialize`, sorted like the Rust expectation.
export const genericAttrs = (el) => {
  const skip = new Set(["data-nve-id", "style", ...printed(el)]);
  return el.attributes.filter((a) => !skip.has(a.name)).map((a) => [a.name, a.value]).sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
};

// Hand-encoded NVE1 frame (surface 1) from the generated tables, for cases without a Rust oracle
// (cycles, root misuse, 100k+ child lists). Ops: ["create", id, kind], ["remove", id],
// ["children", id, ids], ["raw", id, key, string].
export function encodeFrame(ops) {
  const te = new TextEncoder();
  let u8 = new Uint8Array(256), o = 0;
  const take = (n) => {
    if (o + n > u8.length) { const g = new Uint8Array(2 * (o + n)); g.set(u8); u8 = g; }
    return new DataView(u8.buffer, (o += n) - n, n);
  };
  const bytes = (b) => { take(b.length); u8.set(b, o - b.length); };
  const h = take(A.NVE_REC_HEADER_SIZE);
  h.setUint32(A.NVE_REC_HEADER_MAGIC, A.NVE_ABI_MAGIC, true);
  h.setUint16(A.NVE_REC_HEADER_VERSION, A.NVE_ABI_VERSION, true);
  h.setUint32(A.NVE_REC_HEADER_SURFACE_ID, 1, true);
  h.setUint32(A.NVE_REC_HEADER_OP_COUNT, ops.length, true);
  for (const [op, id, a, b] of ops) {
    if (op == "create") {
      take(1).setUint8(0, A.NVE_OP_CREATE_NODE);
      const r = take(A.NVE_REC_CREATE_NODE_SIZE);
      r.setUint32(A.NVE_REC_CREATE_NODE_NODE_ID, id, true);
      r.setUint16(A.NVE_REC_CREATE_NODE_KIND, a, true);
    } else if (op == "remove") {
      take(1).setUint8(0, A.NVE_OP_REMOVE_NODE);
      take(A.NVE_REC_REMOVE_NODE_SIZE).setUint32(A.NVE_REC_REMOVE_NODE_NODE_ID, id, true);
    } else if (op == "children") {
      take(1).setUint8(0, A.NVE_OP_SET_CHILDREN);
      const r = take(A.NVE_REC_SET_CHILDREN_SIZE);
      r.setUint32(A.NVE_REC_SET_CHILDREN_PARENT_ID, id, true);
      r.setUint32(A.NVE_REC_SET_CHILDREN_CHILD_COUNT, a.length, true);
      const ids = take(4 * a.length);
      a.forEach((k, i) => ids.setUint32(4 * i, k, true));
    } else {
      const key = te.encode(a), val = te.encode(b);
      take(1).setUint8(0, A.NVE_OP_SET_RAW_PROP);
      const r = take(A.NVE_REC_SET_RAW_PROP_SIZE);
      r.setUint32(A.NVE_REC_SET_RAW_PROP_NODE_ID, id, true);
      r.setUint16(A.NVE_REC_SET_RAW_PROP_KEY_LEN, key.length, true);
      bytes(key);
      take(1).setUint8(0, A.NVE_VAL_STR);
      take(4).setUint32(0, val.length, true);
      bytes(val);
    }
  }
  return u8.slice(0, o);
}
