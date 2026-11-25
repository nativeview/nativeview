// NVE raw-ABI DOM interpreter: the wasm-bindgen-free web host (research prototype, see
// docs/research/wasm-size/boundary.md).
//
// Rust exports `memory` + nve_init/nve_events/nve_dispatch/nve_frame_len (hosts/web-raw/src/raw.rs).
// One `NVE1` CommandBuffer per frame is decoded here straight out of linear memory (no copies,
// strings via one TextDecoder) and applied to the DOM with the same semantics as
// `nve_backend_web::WebBackend` (minus `<canvas>` NVE_DRAW1). DOM events are captured by ONE
// delegated listener per event type on the mount container and written back into linear memory in
// the `nve_abi::encode_events` EventRing wire format: one wasm call per DOM event, zero closures.

// ---- ABI tables (single source: crates/nve-abi; candidates for nve-codegen output) ----
const MAGIC = 0x3145564e; // "NVE1"
const ROOT = 1;
const K_SCROLL = 3, K_IMAGE = 4, K_INPUT = 5, K_PRESSABLE = 6, K_CANVAS = 7;
const TAGS = ["div", "div", "span", "div", "img", "input", "button", "canvas"]; // ComponentKind -> tag
const DIR = ["column", "row", "column-reverse", "row-reverse"];
const JUSTIFY = ["flex-start", "center", "flex-end", "space-between", "space-around", "space-evenly"];
const ALIGN = ["stretch", "flex-start", "center", "flex-end", "baseline"];
const M_PRESS = 1, M_SCROLL = 4, M_TEXT = 8, M_FOCUS = 16, M_BLUR = 32; // EventMask bits
const E_PRESS = 1, E_SCROLL = 3, E_TEXT = 4, E_FOCUS = 5, E_BLUR = 6, E_LAYOUT = 7, E_CUSTOM = 8; // NativeEventKind
const DRAW_PREFIX = "nve-draw1;b64,"; // NVE_DRAW1 canvas draw list as a base64 attribute string
const FIT = { cover: "cover", contain: "contain", stretch: "fill", center: "none", fill: "fill", none: "none", "scale-down": "scale-down", scaledown: "scale-down" };
const FIT_I = ["cover", "contain", "fill", "none"]; // ImageResizeMode as u8
const A11Y = { accessibilityLabel: "aria-label", accessibility_label: "aria-label", accessibilityRole: "role", accessibility_role: "role", accessibilityHint: "aria-description", accessibility_hint: "aria-description" };

// Rust `{}` for f32: shortest decimal that round-trips through f32.
const f = (v) => {
  for (let p = 1; p < 10; p++) {
    const s = +v.toPrecision(p);
    if (Math.fround(s) === v) return "" + s;
  }
  return "" + v;
};
const td = new TextDecoder(), te = new TextEncoder();
const rgbaOf = (b, o) => "rgba(" + b[o] + "," + b[o + 1] + "," + b[o + 2] + "," + (b[o + 3] / 255).toFixed(3) + ")";

// NVE_DRAW1: "NVE_DRAW1" u16 version, u32 op count @11, ops from 15. Mirrors canvas.rs.
const drawOpCount = (d) => (d && d.length >= 15 && td.decode(d.subarray(0, 9)) == "NVE_DRAW1" ? new DataView(d.buffer, d.byteOffset).getUint32(11, true) : 0);
function paint(el) {
  const n = el.n, d = n.draw, r = el.getBoundingClientRect();
  const w = r.width || n.w || 320, h = r.height || n.h || 72, dpr = Math.min(Math.max(devicePixelRatio || 1, 1), 4);
  const bw = Math.max(1, Math.round(w * dpr)), bh = Math.max(1, Math.round(h * dpr));
  if (el.width != bw) el.width = bw;
  if (el.height != bh) el.height = bh;
  const c = el.getContext("2d");
  if (!c) return;
  c.setTransform(dpr, 0, 0, dpr, 0, 0);
  c.clearRect(0, 0, w, h);
  let ops = drawOpCount(d), o = 15, clips = 0;
  if (!ops) return;
  const v = new DataView(d.buffer, d.byteOffset, d.length), F = () => ((o += 4), v.getFloat32(o - 4, true));
  const col = () => ((o += 4), d[o - 1] ? rgbaOf(d, o - 4) : "");
  const fill = (s) => s && ((c.fillStyle = s), c.fill());
  const stroke = (lw, s) => { if (lw > 0 && s) { c.strokeStyle = s; c.lineWidth = lw; c.lineCap = c.lineJoin = "round"; c.stroke(); } };
  while (ops--) {
    switch (d[o++]) {
      case 1: { const s = col(); c.clearRect(0, 0, w, h); if (s) { c.fillStyle = s; c.fillRect(0, 0, w, h); } break; }
      case 2: { const x = F(), y = F(), rw = F(), rh = F(), s = col(); if (rw > 0 && rh > 0 && s) { c.fillStyle = s; c.fillRect(x, y, rw, rh); } break; }
      case 3: { const x = F(), y = F(), rw = F(), rh = F(), rr = Math.min(Math.max(F(), 0), rw / 2, rh / 2), s = col(); if (rw > 0 && rh > 0) { c.beginPath(); c.roundRect(x, y, rw, rh, rr); fill(s); } break; }
      case 4: { const x = F(), y = F(), rr = F(), s = col(); if (rr > 0) { c.beginPath(); c.arc(x, y, rr, 0, 2 * Math.PI); fill(s); } break; }
      case 5: { c.beginPath(); c.moveTo(F(), F()); c.lineTo(F(), F()); stroke(F(), col()); break; }
      case 6: { const lw = F(), s = col(); let k = ((o += 4), v.getUint32(o - 4, true)); c.beginPath(); for (let i = 0; i < k; i++) i ? c.lineTo(F(), F()) : c.moveTo(F(), F()); if (k > 1) stroke(lw, s); break; }
      case 7: c.save(); c.beginPath(); c.rect(F(), F(), F(), F()); c.clip(); clips++; break;
      case 8: if (clips) { c.restore(); clips--; } break;
      default: ops = 0; // corrupt list: stop, like DrawListDecoder's error path
    }
  }
  while (clips--) c.restore();
}
const truthy = (v) => v === true || (typeof v == "number" ? v !== 0 : typeof v == "string" && !/^(|false|0|no|off)$/i.test(v.trim()));

export const mount = async (source, container) => mountExports((await WebAssembly.instantiateStreaming(source, {})).instance.exports, container);

// `x`: the wasm exports (memory + nve_*), from raw instantiation or wasm-bindgen's `init()`.
export function mountExports(x, container) {
  const mem = x.memory;
  const nodes = new Map(); // NodeId -> element (element.n = node record)
  let dv, u8;
  const view = () => { if (!u8 || u8.buffer !== mem.buffer) { dv = new DataView(mem.buffer); u8 = new Uint8Array(mem.buffer); } };

  const rec = (el, id, kind) => (el.n = { id, kind, mask: 0, lay: "", sty: "", fit: "", comp: false });
  const restyle = (el) => {
    const n = el.n;
    el.style.cssText =
      (n.kind == K_SCROLL ? "overflow:auto;" : n.kind == K_PRESSABLE ? "cursor:pointer;appearance:none;font:inherit;" : n.kind == K_INPUT ? "font:inherit;outline:none;" : n.mask & M_PRESS ? "cursor:pointer;" : "") +
      n.lay + n.sty + (n.fit && "object-fit:" + n.fit + ";");
  };
  const dim = (o) => { const t = u8[o], v = f(dv.getFloat32(o + 1, true)); return t == 1 ? v + "px" : t == 2 ? v + "%" : "auto"; };
  const rgba = (o) => rgbaOf(u8, o);
  const dirty = new Set(); // canvases to repaint after the frame
  const fx = (o) => f(dv.getFloat32(o, true));
  const edges = (o) => fx(o) + "px " + fx(o + 4) + "px " + fx(o + 8) + "px " + fx(o + 12) + "px";

  const setAttr = (el, k, v) => (v == null ? el.removeAttribute(k) : el.setAttribute(k, v));
  const rawProp = (el, key, v) => {
    const n = el.n;
    if (key == "drawList" || key == "draw_list") {
      n.draw = typeof v == "string" && v.startsWith(DRAW_PREFIX) ? Uint8Array.from(atob(v.slice(DRAW_PREFIX.length)), (ch) => ch.charCodeAt(0)) : v instanceof Uint8Array ? v : null;
      el.setAttribute("data-nve-draw-ops", drawOpCount(n.draw));
      return dirty.add(el);
    }
    if (key == "resizeMode" || key == "resize_mode" || key == "objectFit") {
      n.fit = typeof v == "string" ? FIT[v.trim().toLowerCase()] || "" : typeof v == "number" ? FIT_I[v] || "" : "";
      return restyle(el);
    }
    const a = A11Y[key];
    if (a) return setAttr(el, a, typeof v == "string" && v ? v : null);
    if (key == "disabled") { const t = truthy(v); setAttr(el, "disabled", t ? "" : null); return setAttr(el, "aria-disabled", t ? "true" : null); }
    if ((key == "secureTextEntry" || key == "secure_text_entry") && n.kind == K_INPUT) return el.setAttribute("type", truthy(v) ? "password" : "text");
    if (key == "readOnly" || key == "read_only" || key == "readonly") return setAttr(el, "readonly", truthy(v) ? "" : null);
    if (v == null) { el.removeAttribute(key); if (n.kind == K_IMAGE && key == "uri") el.removeAttribute("src"); return; }
    if (typeof v == "boolean") return setAttr(el, key, v ? "" : null);
    if (v instanceof Uint8Array) return;
    if (typeof v == "string") {
      if (key == "value" && n.kind == K_INPUT) { if (el.value !== v) el.value = v; return; }
      if (n.kind == K_IMAGE && key == "uri") el.setAttribute("src", v);
    }
    el.setAttribute(key, v);
  };

  // Decodes and applies one CommandBuffer at `p`. Throws on a corrupt buffer, like CommandDecoder.
  // DOM mutations can fire events synchronously (blur of a removed input, scroll clamping): those
  // are queued while applying and flushed afterwards, so Rust is never re-entered while JS still
  // reads its frame buffer.
  let applying = false, queued = [];
  const apply = (p) => {
    if (!p) return;
    applying = true;
    try { decode(p); } finally { applying = false; }
    if (queued.length) send(queued.splice(0));
  };
  const decode = (p) => {
    view();
    const end = p + x.nve_frame_len();
    if (dv.getUint32(p, true) !== MAGIC) throw new Error("NVE1 magic");
    let ops = dv.getUint32(p + 20, true), o = p + 24, replaced = false;
    const u32 = () => ((o += 4), dv.getUint32(o - 4, true));
    const u16 = () => ((o += 2), dv.getUint16(o - 2, true));
    const skip = (n) => (o += n); // never `o += u16()`: JS reads `o` before u16() advances it
    const str = (len) => ((o += len), td.decode(u8.subarray(o - len, o)));
    while (ops--) {
      if (o >= end) throw new Error("NVE1 truncated");
      const op = u8[o++], id = u32(), el = nodes.get(id);
      switch (op) {
        case 1: { // CreateNode
          const kind = u16();
          skip(u16()); // custom component name: Custom kinds render as <div>
          if (el) { replaced = true; el.remove(); }
          const e = document.createElement(TAGS[kind] || "div");
          e.setAttribute("data-nve-id", id);
          rec(e, id, kind);
          nodes.set(id, e);
          restyle(e);
          if (kind == K_CANVAS) dirty.add(e);
          break;
        }
        case 2: if (el) { el.remove(); nodes.delete(id); } break; // RemoveNode
        case 3: { // SetChildren
          const n = u32(), kids = [];
          for (let i = 0; i < n; i++) { const c = nodes.get(u32()); if (c) kids.push(c); }
          if (el) el.replaceChildren(...kids);
          break;
        }
        case 4: { // SetText
          const t = str(u32());
          if (el) el.n.kind == K_INPUT ? el.value !== t && (el.value = t) : (el.textContent = t);
          break;
        }
        case 5: // SetLayout (82 bytes)
          if (el) {
            const b = o - 5;
            el.n.lay = "display:flex;box-sizing:border-box;flex-direction:" + DIR[u8[b + 35]] + ";justify-content:" + JUSTIFY[u8[b + 36]] + ";align-items:" + ALIGN[u8[b + 37]] +
              ";flex-grow:" + fx(b + 38) + ";flex-shrink:" + fx(b + 42) + ";gap:" + fx(b + 46) + "px;width:" + dim(b + 5) + ";height:" + dim(b + 10) +
              ";padding:" + edges(b + 50) + ";margin:" + edges(b + 66) + ";" +
              (u8[b + 15] ? "min-width:" + dim(b + 15) + ";" : "") + (u8[b + 20] ? "min-height:" + dim(b + 20) + ";" : "") +
              (u8[b + 25] ? "max-width:" + dim(b + 25) + ";" : "") + (u8[b + 30] ? "max-height:" + dim(b + 30) + ";" : "");
            el.n.w = u8[b + 5] == 1 && dv.getFloat32(b + 6, true); // canvas fallback size (Points only)
            el.n.h = u8[b + 10] == 1 && dv.getFloat32(b + 11, true);
            restyle(el);
            if (el.n.kind == K_CANVAS) dirty.add(el);
          }
          o += 77;
          break;
        case 6: // SetStyle (37 bytes)
          if (el) {
            const b = o - 5;
            el.n.sty = "background-color:" + rgba(b + 5) + ";color:" + rgba(b + 9) + ";border:" + fx(b + 17) + "px solid " + rgba(b + 13) +
              ";border-radius:" + fx(b + 21) + "px;opacity:" + fx(b + 25) + ";font-size:" + fx(b + 29) + "px;z-index:" + dv.getInt32(b + 33, true) + ";";
            restyle(el);
          }
          o += 32;
          break;
        case 7: { // SetRawProp
          const key = str(u16()), tag = u8[o++];
          let v = null;
          if (tag == 1) v = !!u8[o++];
          else if (tag == 2) { v = Number(dv.getBigInt64(o, true)); o += 8; }
          else if (tag == 3) { v = dv.getFloat64(o, true); o += 8; }
          else if (tag == 4) v = str(u32());
          else if (tag == 5) { const n = u32(); v = u8.slice(o, (o += n)); }
          else if (tag) throw new Error("NVE1 raw prop tag " + tag);
          if (el) rawProp(el, key, v);
          break;
        }
        case 8: // SetEventMask (u64; only the low 32 bits carry defined EventMask bits)
          if (el) { el.n.mask = dv.getUint32(o, true); restyle(el); }
          o += 8;
          break;
        case 9: skip(u16()); skip(u32()); break; // DispatchCommand: no DOM effect on web
        case 10: o -= 3; break; // Commit carries 1 byte, not a NodeId
        default: throw new Error("NVE1 opcode " + op);
      }
    }
    if (replaced) for (const [id, e] of nodes) if (id != ROOT && !container.contains(e)) nodes.delete(id);
    for (const e of dirty) if (nodes.get(e.n.id) === e) paint(e);
    dirty.clear();
  };

  // ---- EventRing writer: [count u32] { surface u32, node u32, ts u64, kind u8, ptag u8, payload } ----
  // Each event is [node, kind, ptag, payload]; ptag 0 empty, 1 point(f32 x2), 2 scroll(f32 x4),
  // 3 text(string), 5 custom(name string, bytes).
  const send = (evs) => {
    if (applying) return void queued.push(...evs);
    if (!evs.length) return;
    let cap = 4;
    for (const e of evs) cap += 18 + (e[2] == 1 ? 8 : e[2] == 2 || e[2] == 4 ? 16 : e[2] == 3 ? 4 + 3 * e[3].length : e[2] == 5 ? 6 + 3 * e[3].length + e[4].length : 0);
    const s = x.nve_events(cap);
    let o = s;
    view();
    const ts = Math.floor(performance.now() * 1000);
    dv.setUint32(o, evs.length, true);
    o += 4;
    const text = (s) => { const n = te.encodeInto(s, u8.subarray(o + 4)).written; dv.setUint32(o, n, true); o += 4 + n; };
    for (const [id, kind, tag, a, b, c, d] of evs) {
      dv.setUint32(o, 1, true); dv.setUint32(o + 4, id, true);
      dv.setUint32(o + 8, ts >>> 0, true); dv.setUint32(o + 12, ts / 4294967296, true);
      u8[o + 16] = kind; u8[o + 17] = tag; o += 18;
      if (tag == 1 || tag == 2 || tag == 4) for (const v of tag == 1 ? [a, b] : [a, b, c, d]) { dv.setFloat32(o, v, true); o += 4; }
      else if (tag == 3) text(a);
      else if (tag == 5) {
        const n = te.encodeInto(a, u8.subarray(o + 2)).written;
        dv.setUint16(o, n, true); o += 2 + n;
        dv.setUint32(o, b.length, true); u8.set(b, o + 4); o += 4 + b.length;
      }
    }
    apply(x.nve_dispatch(o - s));
  };

  // Delegation: nearest NVE node of a DOM event target, and every ancestor node whose mask matches
  // (per-node listeners would all fire as the event bubbles).
  const chain = (t, bit) => { const r = []; for (; t; t = t === container ? null : t.parentNode) if (t.n && t.n.mask & bit) r.push(t.n.id); return r; };
  const on = (type, fn, cap) => container.addEventListener(type, fn, cap);
  on("click", (e) => send(chain(e.target, M_PRESS).map((id) => [id, E_PRESS, 1, e.clientX, e.clientY])));
  on("input", (e) => !e.target.n?.comp && send(chain(e.target, M_TEXT).map((id) => [id, E_TEXT, 3, e.target.value])));
  on("compositionstart", (e) => e.target.n && (e.target.n.comp = true));
  on("compositionend", (e) => { const n = e.target.n; if (n?.kind == K_INPUT) { n.comp = false; send([[n.id, E_TEXT, 3, e.target.value]]); } });
  on("scroll", (e) => { const t = e.target, n = t.n; if (n && (n.kind == K_SCROLL || n.mask & M_SCROLL)) send([[n.id, E_SCROLL, 2, t.scrollLeft, t.scrollTop, t.scrollWidth, t.scrollHeight]]); }, true);
  on("focusin", (e) => { const n = e.target.n; if (n && (n.kind == K_INPUT || n.mask & M_FOCUS)) send([[n.id, E_FOCUS, 0]]); });
  on("focusout", (e) => { const n = e.target.n; if (n && (n.kind == K_INPUT || n.mask & M_BLUR)) send([[n.id, E_BLUR, 0]]); });
  on("keydown", (e) => {
    const n = e.target.n;
    if (n?.kind != K_INPUT || n.comp || e.isComposing || e.keyCode == 229) return;
    if (e.key == "Enter" && !e.shiftKey && !e.metaKey && !e.ctrlKey && !e.altKey) {
      e.preventDefault(); e.stopPropagation();
      send([[ROOT, E_CUSTOM, 5, "submit", te.encode(e.target.value)]]);
    }
  });
  addEventListener("keydown", (e) => {
    if (e.isComposing || e.keyCode == 229) return;
    const k = e.key, cmdK = (e.metaKey || e.ctrlKey) && k.toLowerCase() == "k";
    if (!cmdK && !/^(ArrowUp|ArrowDown|Enter|Escape)$/.test(k)) return;
    if (cmdK) e.preventDefault();
    const kb = te.encode(k), nk = new Uint8Array(4 + kb.length);
    nk.set([78, 75, 49, e.metaKey | (e.ctrlKey << 1) | (e.shiftKey << 2) | (e.altKey << 3)]);
    nk.set(kb, 4);
    send([[ROOT, E_CUSTOM, 5, "keydown", nk]]);
  });

  container.textContent = "";
  container.setAttribute("data-nve-id", ROOT);
  rec(container, ROOT, 0).lay = "display:flex;flex-direction:column;box-sizing:border-box;width:100%;height:100%;";
  restyle(container);
  nodes.set(ROOT, container);
  apply(x.nve_init(1));
  send([[ROOT, E_LAYOUT, 4, 0, 0, container.clientWidth, container.clientHeight]]);
  return { exports: x, nodes, apply };
}
