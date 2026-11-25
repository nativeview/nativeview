// Shared harness for the nve_dom.js parity suite: fixtures written by
// `cargo test -p nve-backend-web --test dom_parity`, a WebAssembly.Memory host, and a serializer
// reproducing `WebBackend::render_html()`'s format from the DOM.
import { readFileSync } from "node:fs";
import * as A from "../nve_dom_abi.generated.js";
import { createDom, num } from "../nve_dom.js";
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
const BARE = new Set(["disabled", "readonly"]);
// `fmt_html_into` attribute order and the component kinds it prints them for.
const ORDER = [
  ["src", A.NVE_COMP_IMAGE], ["alt", A.NVE_COMP_IMAGE], ["data-nve-draw-ops", A.NVE_COMP_SKIA_CANVAS],
  ["aria-label"], ["role"], ["aria-description"], ["disabled"], ["aria-disabled"], ["type", A.NVE_COMP_TEXT_INPUT], ["readonly"],
];
const printed = (el) => ORDER.filter(([name, kind]) => (kind === undefined || el.n.kind == kind) && el.hasAttribute(name)).map(([n]) => n);

// `render_html()` format: data-nve-id, mapped attributes in fixed order, inline style, text (raw),
// children; `<pre>` semantic tags serialize their `<code>` wrapper's content (the mirror has none).
export function serialize(el) {
  if (!el) return "";
  let s = "<" + el.localName + ' data-nve-id="' + el.getAttribute("data-nve-id") + '"';
  for (const name of printed(el)) s += BARE.has(name) ? " " + name : " " + name + '="' + esc(el.getAttribute(name)) + '"';
  s += ' style="' + el.style.cssText + '">';
  if (el.n.kind == A.NVE_COMP_TEXT_INPUT) s += el.value;
  else for (const c of (el.n.wrap ? el.firstChild : el).childNodes) s += c.nodeType == 3 ? c.data : serialize(c);
  return s + "</" + el.localName + ">";
}

// Every attribute not printed by `serialize`, sorted like the Rust expectation.
export const genericAttrs = (el) => {
  const skip = new Set(["data-nve-id", "style", ...printed(el)]);
  return el.attributes.filter((a) => !skip.has(a.name)).map((a) => [a.name, a.value]).sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
};

// Until `nve_abi::num` lands in nve-backend-web's CSS writer, the mirror prints f32 with `{}` and
// alpha with `{:.3}`. Both are exact f32 round trips, so mapping every style number through
// `num(fround(x))` yields what the num codec prints (a no-op once it lands). Hex colors are skipped.
const NUM = /(?<![\w#.])-?(?:\d+(?:\.\d+)?|NaN|inf)/g;
export const normalizeExpected = (html) =>
  html.replace(/ style="([^"]*)"/g, (_, css) => ' style="' + css.replace(NUM, (t) => num(Math.fround(Number(t.replace("inf", "Infinity"))))) + '"');
