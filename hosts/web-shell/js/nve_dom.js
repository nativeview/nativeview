// NVE DOM interpreter: applies `NVE1` CommandBuffers straight out of wasm linear memory to the DOM
// and writes DOM events back as an `nve_abi::encode_events` EventRing. Replaces wasm-bindgen +
// web-sys DOM application (docs/research/wasm-size/boundary.md).
//
// Semantic spec: `nve_backend_web::WebBackend` (`render_html()` mirror, ARIA/input mapping, raw CSS
// props, semantic HTML5 tags, object-fit, NVE_DRAW1 canvas, keyed LIS reconcile, delegated events,
// IME guard, NK1 keydown). Pinned by `crates/nve-backend-web/tests/dom_parity.rs` + `js/test/`.
// Every wire number comes from the generated tables; CSS numbers follow `nve_abi::num` (fixed
// point, at most 3 decimals).
//
// Host contract (`createDom(container, host)`):
//   host.memory          WebAssembly.Memory holding frames and the event buffer (not shared).
//   host.events(cap)     reserves `cap` bytes for an EventRing in linear memory, returns the pointer.
//   host.dispatch(len)   hands the written EventRing to Rust (`NveApp::dispatch_events`); the host
//                        applies any resulting frame through `apply`.
// `apply(ptr, len)` validates the whole frame first and throws `Error("nve_dom: ...")` on a
// corrupt or truncated buffer before touching the DOM. DOM events raised while a frame is applied
// (blur of a removed focused input, scroll clamping) are queued and dispatched after it, so Rust is
// never re-entered mid-frame.
import * as A from "./nve_dom_abi.generated.js";

import { fail, lc, num, rgba, setAttr, str, td, trim } from "./nve_util.js";
import { isNativeKey, nvCommand, nvDefaults, nvNew, nvProps, nvSync } from "./nve_native_view.js";

export { num };
const te = new TextEncoder();

// `is_truthy_raw_prop`.
const truthy = (v) =>
  v === true || (str(v) ? !/^(|false|0|no|off)$/i.test(trim(v)) : typeof v == "bigint" ? v != 0n : typeof v == "number" && v != 0);

// ---- CSS (`MirrorElement::combined_css_into`) ----
const color = (u8, o) => rgba(u8[o + A.NVE_REC_COLOR_R], u8[o + A.NVE_REC_COLOR_G], u8[o + A.NVE_REC_COLOR_B], u8[o + A.NVE_REC_COLOR_A]);
const dim = (dv, u8, o) => {
  const t = u8[o + A.NVE_REC_DIMENSION_TAG];
  return t == A.NVE_DIM_AUTO ? "auto" : num(dv.getFloat32(o + A.NVE_REC_DIMENSION_VALUE, true)) + A.NVE_DIM_UNIT[t];
};
const px = (dv, o) => num(dv.getFloat32(o, true)) + "px";
const edges = (dv, o) =>
  px(dv, o + A.NVE_REC_EDGE_INSETS_TOP) + " " + px(dv, o + A.NVE_REC_EDGE_INSETS_RIGHT) + " " +
  px(dv, o + A.NVE_REC_EDGE_INSETS_BOTTOM) + " " + px(dv, o + A.NVE_REC_EDGE_INSETS_LEFT);
const MIN_MAX = [
  ["min-width", A.NVE_REC_SET_LAYOUT_MIN_WIDTH], ["min-height", A.NVE_REC_SET_LAYOUT_MIN_HEIGHT],
  ["max-width", A.NVE_REC_SET_LAYOUT_MAX_WIDTH], ["max-height", A.NVE_REC_SET_LAYOUT_MAX_HEIGHT],
];
// `layout_to_css_into` for the SetLayout record at `b` (enum bytes already validated).
const layoutCss = (dv, u8, b) => {
  let css = "display:flex;box-sizing:border-box;flex-direction:" + A.NVE_FLEX_DIRECTION_CSS[u8[b + A.NVE_REC_SET_LAYOUT_FLEX_DIRECTION]] +
    ";justify-content:" + A.NVE_FLEX_JUSTIFY_CSS[u8[b + A.NVE_REC_SET_LAYOUT_JUSTIFY_CONTENT]] +
    ";align-items:" + A.NVE_FLEX_ALIGN_CSS[u8[b + A.NVE_REC_SET_LAYOUT_ALIGN_ITEMS]] +
    ";flex-grow:" + num(dv.getFloat32(b + A.NVE_REC_SET_LAYOUT_FLEX_GROW, true)) +
    ";flex-shrink:" + num(dv.getFloat32(b + A.NVE_REC_SET_LAYOUT_FLEX_SHRINK, true)) +
    ";gap:" + px(dv, b + A.NVE_REC_SET_LAYOUT_GAP) +
    ";width:" + dim(dv, u8, b + A.NVE_REC_SET_LAYOUT_WIDTH) + ";height:" + dim(dv, u8, b + A.NVE_REC_SET_LAYOUT_HEIGHT) +
    ";padding:" + edges(dv, b + A.NVE_REC_SET_LAYOUT_PADDING) + ";margin:" + edges(dv, b + A.NVE_REC_SET_LAYOUT_MARGIN) + ";";
  for (const [k, o] of MIN_MAX) if (u8[b + o + A.NVE_REC_DIMENSION_TAG] != A.NVE_DIM_AUTO) css += k + ":" + dim(dv, u8, b + o) + ";";
  return css;
};
// `style_to_css_into` for the SetStyle record at `b`.
const styleCss = (dv, u8, b) =>
  "background-color:" + color(u8, b + A.NVE_REC_SET_STYLE_BACKGROUND) + ";color:" + color(u8, b + A.NVE_REC_SET_STYLE_TEXT_COLOR) +
  ";border:" + px(dv, b + A.NVE_REC_SET_STYLE_BORDER_WIDTH) + " solid " + color(u8, b + A.NVE_REC_SET_STYLE_BORDER_COLOR) +
  ";border-radius:" + px(dv, b + A.NVE_REC_SET_STYLE_BORDER_RADIUS) + ";opacity:" + num(dv.getFloat32(b + A.NVE_REC_SET_STYLE_OPACITY, true)) +
  ";font-size:" + px(dv, b + A.NVE_REC_SET_STYLE_FONT_SIZE) + ";z-index:" + dv.getInt32(b + A.NVE_REC_SET_STYLE_Z_INDEX, true) + ";";
// Default `LayoutProps` / `StyleProps` (zeroed enum bytes = Column/FlexStart/Stretch/Auto).
const record = (size, init) => { const u8 = new Uint8Array(size), dv = new DataView(u8.buffer); init(dv, u8); return [dv, u8, 0]; };
const DEFAULT_LAYOUT = layoutCss(...record(A.NVE_REC_SET_LAYOUT_SIZE, (dv) => dv.setFloat32(A.NVE_REC_SET_LAYOUT_FLEX_SHRINK, 1, true)));
// `WebBackend::mount_into`: the container fills its parent.
const ROOT_LAYOUT = layoutCss(...record(A.NVE_REC_SET_LAYOUT_SIZE, (dv, u8) => {
  dv.setFloat32(A.NVE_REC_SET_LAYOUT_FLEX_SHRINK, 1, true);
  for (const o of [A.NVE_REC_SET_LAYOUT_WIDTH, A.NVE_REC_SET_LAYOUT_HEIGHT]) {
    u8[o + A.NVE_REC_DIMENSION_TAG] = A.NVE_DIM_PERCENT;
    dv.setFloat32(o + A.NVE_REC_DIMENSION_VALUE, 100, true);
  }
}));
const DEFAULT_STYLE = styleCss(...record(A.NVE_REC_SET_STYLE_SIZE, (dv, u8) => {
  u8[A.NVE_REC_SET_STYLE_TEXT_COLOR + A.NVE_REC_COLOR_A] = 255;
  dv.setFloat32(A.NVE_REC_SET_STYLE_OPACITY, 1, true);
  dv.setFloat32(A.NVE_REC_SET_STYLE_FONT_SIZE, 16, true);
}));
const kindCss = (kind, mask) =>
  kind == A.NVE_COMP_SCROLL_VIEW ? "overflow:auto;"
  : kind == A.NVE_COMP_PRESSABLE ? "cursor:pointer;appearance:none;background:transparent;font-family:inherit;"
  : kind == A.NVE_COMP_TEXT_INPUT ? "font-family:inherit;outline:none;"
  : mask & A.NVE_MASK_PRESS ? "cursor:pointer;" : "";

// String-keyed lookup tables have no prototype: raw-prop keys/values like "constructor" or
// "__proto__" must miss, not hit `Object.prototype`.
// ---- Raw CSS props (`RawStyleProps`): slot per key, emitted in slot order ----
// [canonical key, CSS property, default value that is omitted]; the last slot is the image fit.
const RAW_CSS = [
  [A.NVE_KEY_FONT_WEIGHT, "font-weight", /^(normal|400)$/i], [A.NVE_KEY_TEXT_ALIGN, "text-align", /^(left|start)$/i],
  [A.NVE_KEY_BOX_SHADOW, "box-shadow", /^none$/i], [A.NVE_KEY_OVERFLOW, "overflow", /^visible$/i],
  [A.NVE_KEY_FLEX_WRAP, "flex-wrap", /^nowrap$/i], [A.NVE_KEY_RESIZE_MODE, "object-fit", /^$/],
];
const RAW_CSS_SLOT = new Map(RAW_CSS.map(([key], slot) => [key, slot]));
const FIT_SLOT = RAW_CSS.length - 1;
const FIT_EXTRA = { __proto__: null, fill: "fill", none: "none", "scale-down": "scale-down", scaledown: "scale-down" };
const fit = (v) => {
  if (str(v)) {
    const t = lc(trim(v)), m = A.NVE_RESIZE_NAME.indexOf(t);
    return m < 0 ? FIT_EXTRA[t] : A.NVE_RESIZE_CSS[m];
  }
  return typeof v == "bigint" && v >= 0n && v < 256n ? A.NVE_RESIZE_CSS[Number(v)] : undefined;
};
const rawCssValue = (slot, v) =>
  slot == FIT_SLOT ? fit(v)
  : str(v) ? trim(v) || undefined
  : typeof v == "bigint" ? "" + v
  : typeof v == "number" && isFinite(v) ? num(v) : undefined;

// ---- Semantic HTML5 tags (`resolve_semantic_tag`) ----
const SEMANTIC = new Set([A.NVE_KEY_ACCESSIBILITY_ROLE, A.NVE_KEY_ARIA_LEVEL, "href"]);
const ROLE_TAG = { __proto__: null, navigation: "nav", main: "main", article: "article", complementary: "aside", banner: "header", contentinfo: "footer", code: "code" };
const I64_MIN = -(2n ** 63n), I64_MAX = 2n ** 63n - 1n;
const level = (v) => {
  if (typeof v == "number" && isFinite(v)) v = Math.trunc(v);
  else if (str(v) && /^[+-]?\d+$/.test(trim(v))) v = BigInt(trim(v)), v = v < I64_MIN || v > I64_MAX ? 2 : v;
  else if (typeof v != "bigint") v = 2;
  return v < 1 ? 1 : v > 6 ? 6 : Number(v);
};
// -> [tag, wrapCode]
const semanticTag = (kind, m) => {
  const role = m.get(A.NVE_KEY_ACCESSIBILITY_ROLE);
  if (str(role)) {
    const r = lc(trim(role)), href = m.get("href");
    if (r == "heading") return ["h" + level(m.get(A.NVE_KEY_ARIA_LEVEL)), false];
    if (r == "codeblock") return ["pre", true];
    if (ROLE_TAG[r]) return [ROLE_TAG[r], false];
    if (r == "link" && str(href) && trim(href)) return ["a", false];
  }
  return [A.NVE_COMP_HTML[kind], false];
};

// ---- NVE_DRAW1: one walker validates (`DrawListDecoder`) and paints (`paint_canvas_element`) ----
const B64 = /^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/;
const DRAW_SIZE = {
  [A.NVE_DRAW_OP_CLEAR]: A.NVE_REC_DRAW_CLEAR_SIZE, [A.NVE_DRAW_OP_FILL_RECT]: A.NVE_REC_DRAW_FILL_RECT_SIZE,
  [A.NVE_DRAW_OP_FILL_ROUNDED_RECT]: A.NVE_REC_DRAW_FILL_ROUNDED_RECT_SIZE, [A.NVE_DRAW_OP_FILL_CIRCLE]: A.NVE_REC_DRAW_FILL_CIRCLE_SIZE,
  [A.NVE_DRAW_OP_STROKE_LINE]: A.NVE_REC_DRAW_STROKE_LINE_SIZE, [A.NVE_DRAW_OP_STROKE_POLYLINE]: A.NVE_REC_DRAW_STROKE_POLYLINE_SIZE,
  [A.NVE_DRAW_OP_CLIP_RECT]: A.NVE_REC_DRAW_CLIP_RECT_SIZE, [A.NVE_DRAW_OP_RESTORE_CLIP]: 0,
};
const DRAW_COLOR = {
  [A.NVE_DRAW_OP_CLEAR]: A.NVE_REC_DRAW_CLEAR_COLOR, [A.NVE_DRAW_OP_FILL_RECT]: A.NVE_REC_DRAW_FILL_RECT_COLOR,
  [A.NVE_DRAW_OP_FILL_ROUNDED_RECT]: A.NVE_REC_DRAW_FILL_ROUNDED_RECT_COLOR, [A.NVE_DRAW_OP_FILL_CIRCLE]: A.NVE_REC_DRAW_FILL_CIRCLE_COLOR,
  [A.NVE_DRAW_OP_STROKE_LINE]: A.NVE_REC_DRAW_STROKE_LINE_COLOR, [A.NVE_DRAW_OP_STROKE_POLYLINE]: A.NVE_REC_DRAW_STROKE_POLYLINE_COLOR,
};
// `drawList` prop bytes: a Uint8Array, or strict base64 with or without the attribute prefix.
const drawBytes = (v) => {
  if (!str(v)) return v instanceof Uint8Array ? v : null;
  const b = v.startsWith(A.NVE_DRAW_ATTR_PREFIX) ? v.slice(A.NVE_DRAW_ATTR_PREFIX.length) : v;
  return b && B64.test(b) ? Uint8Array.from(atob(b), (ch) => ch.charCodeAt(0)) : null;
};
// Without `c`: validates the list (bounds, every f32 finite, no trailing bytes) and returns its op
// count, 0 when invalid. With `c`: paints a validated list into a `w` x `h` CSS-pixel context.
// Each op's floats arrive in record field order (color and polyline point count excluded).
const walk = (d, c, w, h) => {
  if (!d || d.length < A.NVE_REC_DRAW_HEADER_SIZE) return 0;
  const dv = new DataView(d.buffer, d.byteOffset, d.length), magic = A.NVE_DRAW_MAGIC;
  const ops = dv.getUint32(A.NVE_REC_DRAW_HEADER_OP_COUNT, true), POLY = A.NVE_DRAW_OP_STROKE_POLYLINE;
  let o = A.NVE_REC_DRAW_HEADER_SIZE, clips = 0;
  for (let i = 0; i < magic.length; i++) if (d[A.NVE_REC_DRAW_HEADER_MAGIC + i] != magic.charCodeAt(i)) return 0;
  if (dv.getUint16(A.NVE_REC_DRAW_HEADER_VERSION, true) != A.NVE_DRAW_VERSION || ops > A.NVE_DRAW_MAX_OPS || d.length - o < ops) return 0;
  for (let k = ops; k--;) {
    const op = d[o++], size = DRAW_SIZE[op], at = DRAW_COLOR[op], v = [];
    if (size == null || o + size > d.length) return 0;
    const n = op == POLY ? dv.getUint32(o + A.NVE_REC_DRAW_STROKE_POLYLINE_POINT_COUNT, true) : 0, end = size + n * A.NVE_REC_POINT_SIZE;
    if (n > A.NVE_DRAW_MAX_POLYLINE_POINTS || o + end > d.length) return 0;
    let col = "";
    for (let i = 0; i < end; i += 4)
      if (i === at) col = d[o + i + A.NVE_REC_COLOR_A] ? color(d, o + i) : "";
      else if (op != POLY || i != A.NVE_REC_DRAW_STROKE_POLYLINE_POINT_COUNT) v.push(dv.getFloat32(o + i, true));
    o += end;
    if (!v.every(isFinite)) return 0;
    if (!c) continue;
    const [x, y, p, q, r] = v;
    if (op == A.NVE_DRAW_OP_CLEAR) {
      c.clearRect(0, 0, w, h);
      if (col) c.fillStyle = col, c.fillRect(0, 0, w, h);
    } else if (op == A.NVE_DRAW_OP_CLIP_RECT) c.save(), c.beginPath(), c.rect(x, y, p, q), c.clip(), clips++;
    else if (op == A.NVE_DRAW_OP_RESTORE_CLIP) clips && (c.restore(), clips--);
    else if (!col);
    else if (op == A.NVE_DRAW_OP_FILL_RECT) p > 0 && q > 0 && ((c.fillStyle = col), c.fillRect(x, y, p, q));
    else if (op == A.NVE_DRAW_OP_FILL_ROUNDED_RECT) {
      const s = Math.min(Math.max(r, 0), p / 2, q / 2), X = x + p, Y = y + q;
      if (p > 0 && q > 0) {
        c.fillStyle = col;
        if (s > 0) {
          c.beginPath(); c.moveTo(x + s, y);
          for (const [lx, ly, cx, cy, ex, ey] of [[X - s, y, X, y, X, y + s], [X, Y - s, X, Y, X - s, Y], [x + s, Y, x, Y, x, Y - s], [x, y + s, x, y, x + s, y]])
            c.lineTo(lx, ly), c.quadraticCurveTo(cx, cy, ex, ey);
          c.closePath(); c.fill();
        } else c.fillRect(x, y, p, q);
      }
    } else if (op == A.NVE_DRAW_OP_FILL_CIRCLE) p > 0 && (c.beginPath(), c.arc(x, y, p, 0, 2 * Math.PI), (c.fillStyle = col), c.fill());
    else if (op == POLY ? n > 1 && x > 0 : r > 0) {
      c.beginPath();
      if (op == POLY) for (let i = 0; i < n; i++) c[i ? "lineTo" : "moveTo"](v[1 + 2 * i], v[2 + 2 * i]);
      else c.moveTo(x, y), c.lineTo(p, q);
      c.strokeStyle = col; c.lineWidth = op == POLY ? x : r; c.lineCap = "round";
      if (op == POLY) c.lineJoin = "round";
      c.stroke();
    }
  }
  while (clips--) c.restore();
  return o == d.length ? ops : 0;
};

// Canvas backing store at the element's CSS size `r` (layout fallback) x clamped DPR, then the
// list. A canvas retagged by a semantic role is no `<canvas>` any more and is skipped.
const paint = (el, r, win) => {
  const n = el.n, dp = win.devicePixelRatio;
  const w = r.width > 0 ? r.width : n.w || 320, h = r.height > 0 ? r.height : n.h || 72;
  const dpr = isFinite(dp) && dp > 0 ? Math.min(Math.max(dp, 1), 4) : 1;
  const bw = Math.max(1, Math.round(w * dpr)), bh = Math.max(1, Math.round(h * dpr));
  if (el.width != bw) el.width = bw;
  if (el.height != bh) el.height = bh;
  const c = el.getContext("2d");
  if (!c) return;
  c.setTransform(dpr, 0, 0, dpr, 0, 0);
  c.clearRect(0, 0, w, h);
  walk(n.draw, c, w, h);
};

// ---- Keyed child reconcile (`plan_keyed_child_ops`): keep the LIS of surviving children ----
const stableSet = (pos) => {
  const tails = [], prev = [], keep = new Set();
  pos.forEach((v, j) => {
    if (v < 0) return;
    let lo = 0, hi = tails.length;
    while (lo < hi) { const mid = (lo + hi) >> 1; pos[tails[mid]] < v ? (lo = mid + 1) : (hi = mid); }
    prev[j] = lo ? tails[lo - 1] : -1;
    tails[lo] = j;
  });
  for (let j = tails.length ? tails[tails.length - 1] : -1; j >= 0; j = prev[j]) keep.add(j);
  return keep;
};
const reconcile = (box, kids, keepText) => {
  const want = new Set(kids), at = new Map();
  for (const c of [...box.childNodes]) if (!want.has(c) && !(keepText && c.nodeType == 3)) c.remove();
  let i = 0;
  for (const c of box.childNodes) if (want.has(c)) at.set(c, i++);
  const keep = stableSet(kids.map((k) => (at.has(k) ? at.get(k) : -1)));
  let anchor = null;
  for (let j = kids.length; j--;) {
    if (!keep.has(j)) box.insertBefore(kids[j], anchor); // `kids` never holds an ancestor of `box`
    anchor = kids[j];
  }
};

// ---- CommandBuffer parse: validates the whole frame and decodes every value before any DOM
// mutation (`CommandDecoder` error semantics: magic, version, opcode, enums, UTF-8, truncation,
// trailing bytes). Returns [surfaceId, ops].
const parse = (u8, dv, p, len) => {
  const end = p + len;
  let o = p;
  const take = (n) => (o + n > end ? fail("truncated frame") : (o += n) - n);
  const text = (n) => { const s = take(n); try { return td.decode(u8.subarray(s, o)); } catch { fail("invalid UTF-8"); } };
  const u16 = (b) => dv.getUint16(b, true), u32 = (b) => dv.getUint32(b, true);
  const enumByte = (table, b) => (table[u8[b]] === undefined ? fail("invalid enum " + u8[b]) : 0);
  if (p < 0 || len < 0 || end > u8.length) fail("frame out of bounds");
  if (len < A.NVE_REC_HEADER_SIZE) fail("truncated header");
  if (u32(p + A.NVE_REC_HEADER_MAGIC) != A.NVE_ABI_MAGIC) fail("bad magic");
  if (u16(p + A.NVE_REC_HEADER_VERSION) != A.NVE_ABI_VERSION) fail("unsupported version");
  const ops = [];
  take(A.NVE_REC_HEADER_SIZE);
  for (let k = u32(p + A.NVE_REC_HEADER_OP_COUNT); k--;) {
    const op = u8[take(1)];
    let b, r;
    switch (op) {
      case A.NVE_OP_CREATE_NODE:
        b = take(A.NVE_REC_CREATE_NODE_SIZE);
        r = u16(b + A.NVE_REC_CREATE_NODE_KIND);
        if (A.NVE_COMP_HTML[r] === undefined) fail("invalid component kind " + r);
        r = [r, u16(b + A.NVE_REC_CREATE_NODE_NAME_LEN) ? text(u16(b + A.NVE_REC_CREATE_NODE_NAME_LEN)) : undefined]; // custom name
        break;
      case A.NVE_OP_REMOVE_NODE: b = take(A.NVE_REC_REMOVE_NODE_SIZE); r = []; break;
      case A.NVE_OP_SET_CHILDREN: {
        b = take(A.NVE_REC_SET_CHILDREN_SIZE);
        const n = u32(b + A.NVE_REC_SET_CHILDREN_CHILD_COUNT), s = take(n * 4);
        r = [Array.from({ length: n }, (_, i) => u32(s + i * 4))];
        break;
      }
      case A.NVE_OP_SET_TEXT: b = take(A.NVE_REC_SET_TEXT_SIZE); r = [text(u32(b + A.NVE_REC_SET_TEXT_TEXT_LEN))]; break;
      case A.NVE_OP_SET_LAYOUT: {
        b = take(A.NVE_REC_SET_LAYOUT_SIZE);
        for (const d of [A.NVE_REC_SET_LAYOUT_WIDTH, A.NVE_REC_SET_LAYOUT_HEIGHT, ...MIN_MAX.map((m) => m[1])]) enumByte(A.NVE_DIM_UNIT, b + d + A.NVE_REC_DIMENSION_TAG);
        enumByte(A.NVE_FLEX_DIRECTION_CSS, b + A.NVE_REC_SET_LAYOUT_FLEX_DIRECTION);
        enumByte(A.NVE_FLEX_JUSTIFY_CSS, b + A.NVE_REC_SET_LAYOUT_JUSTIFY_CONTENT);
        enumByte(A.NVE_FLEX_ALIGN_CSS, b + A.NVE_REC_SET_LAYOUT_ALIGN_ITEMS);
        // Canvas fallback size: positive `Points` width/height only.
        const pts = (d) => { const v = dv.getFloat32(b + d + A.NVE_REC_DIMENSION_VALUE, true); return u8[b + d + A.NVE_REC_DIMENSION_TAG] == A.NVE_DIM_POINTS && v > 0 ? v : 0; };
        r = [layoutCss(dv, u8, b), pts(A.NVE_REC_SET_LAYOUT_WIDTH), pts(A.NVE_REC_SET_LAYOUT_HEIGHT)];
        break;
      }
      case A.NVE_OP_SET_STYLE: b = take(A.NVE_REC_SET_STYLE_SIZE); r = [styleCss(dv, u8, b)]; break;
      case A.NVE_OP_SET_RAW_PROP: {
        b = take(A.NVE_REC_SET_RAW_PROP_SIZE);
        const key = text(u16(b + A.NVE_REC_SET_RAW_PROP_KEY_LEN)), tag = u8[take(1)];
        let v = null;
        if (tag == A.NVE_VAL_BOOL) v = u8[take(1)] != 0;
        else if (tag == A.NVE_VAL_I64) v = dv.getBigInt64(take(8), true);
        else if (tag == A.NVE_VAL_F64) v = dv.getFloat64(take(8), true);
        else if (tag == A.NVE_VAL_STR) v = text(u32(take(4)));
        else if (tag == A.NVE_VAL_BYTES) { const n = u32(take(4)), s = take(n); v = u8.slice(s, o); }
        else if (tag != A.NVE_VAL_NULL) fail("invalid raw prop tag " + tag);
        r = [key, v];
        break;
      }
      case A.NVE_OP_SET_EVENT_MASK: b = take(A.NVE_REC_SET_EVENT_MASK_SIZE); r = [u32(b + A.NVE_REC_SET_EVENT_MASK_MASK)]; break;
      case A.NVE_OP_DISPATCH_COMMAND: { // [name, NVNC payload] for native views
        b = take(A.NVE_REC_DISPATCH_COMMAND_SIZE);
        const name = text(u16(b + A.NVE_REC_DISPATCH_COMMAND_NAME_LEN)), n = u32(take(4)), s = take(n);
        r = [name, u8.slice(s, o)];
        break;
      }
      case A.NVE_OP_COMMIT: take(A.NVE_REC_COMMIT_SIZE); continue;
      default: fail("unknown opcode " + op);
    }
    ops.push([op, u32(b), ...r]); // every node-bearing record starts with its node id
  }
  if (o != end) fail("trailing bytes");
  return [u32(p + A.NVE_REC_HEADER_SURFACE_ID), ops];
};

// Decoder-only entry (validation + decoded ops of a standalone frame), used by the parity fuzz.
export const decodeFrame = (u8) => parse(u8, new DataView(u8.buffer, u8.byteOffset, u8.length), 0, u8.length)[1];

const nonEmpty = (v) => (str(v) && v ? v : null);
const flag = (attr, on) => (el, v) => setAttr(el, attr, truthy(v) ? on : null);
// Raw-prop keys that own derived attributes (`map_a11y_or_input_attr`, image src/alt): a change
// rewrites only that key's attributes, so generic attributes of other keys survive.
// [key, set(el, value), only for kind].
const DERIVED = [
  [A.NVE_KEY_ACCESSIBILITY_LABEL, (el, v) => setAttr(el, "aria-label", nonEmpty(v))],
  [A.NVE_KEY_ACCESSIBILITY_ROLE, (el, v) => setAttr(el, "role", nonEmpty(v))],
  [A.NVE_KEY_ACCESSIBILITY_HINT, (el, v) => setAttr(el, "aria-description", nonEmpty(v))],
  ["disabled", (el, v) => (flag("disabled", "")(el, v), flag("aria-disabled", "true")(el, v))],
  [A.NVE_KEY_READ_ONLY, flag("readonly", "")],
  [A.NVE_KEY_SECURE_TEXT_ENTRY, flag("type", "password"), A.NVE_COMP_TEXT_INPUT],
  [A.NVE_KEY_SRC, (el, v) => setAttr(el, "src", str(v) ? v : null), A.NVE_COMP_IMAGE],
  ["alt", (el, v) => setAttr(el, "alt", str(v) ? v : null), A.NVE_COMP_IMAGE],
];
// Attributes the interpreter owns; raw props never overwrite them.
const RESERVED = /^(style|data-nve-id)$/i;
const isInputEl = (el) => el.localName == "input";

export function createDom(container, host) {
  const doc = container.ownerDocument, win = doc.defaultView, mem = host.memory;
  const nodes = new Map(); // NodeId -> element; element.n = node record
  // Child id -> parent id: one parent per node, as in the DOM (`WebBackend::adopt_children`).
  const parents = new Map();
  let u8, dv, surface = 1, applying = false, queued = []; // surface: `WebBackend::new()` default until a frame names one
  const view = () => { if (u8?.buffer !== mem.buffer) u8 = new Uint8Array(mem.buffer), dv = new DataView(mem.buffer); };

  // `create_dom_element_for_tag`: SVG lives in its own namespace.
  const make = (tag) => (tag == "svg" ? doc.createElementNS("http://www.w3.org/2000/svg", tag) : doc.createElement(tag));
  // `nv`: native view state of a `Custom` node (`NativeViewNodeState`), its tag wins over semantics.
  const node = (el, id, kind, nv = null) => {
    el.n = { id, kind, mask: 0, lay: DEFAULT_LAYOUT, sty: DEFAULT_STYLE, css: null, raw: new Map(), rc: [], kids: new Set(), text: null, wrap: false, draw: null, w: 0, h: 0, comp: false, nv };
    el.setAttribute("data-nve-id", "" + id);
    nodes.set(id, el);
    return el;
  };
  const box = (el) => (el.n.wrap ? el.firstChild : el);
  const restyle = (el) => {
    const n = el.n;
    let css = kindCss(n.kind, n.mask) + n.lay + n.sty;
    n.rc.forEach((v, i) => { if (v !== undefined && !RAW_CSS[i][2].test(v)) css += RAW_CSS[i][1] + ":" + v + ";"; });
    if (n.nv) css += n.nv.css;
    if (n.css !== css) el.style.cssText = n.css = css;
  };
  // `sync_dom_raw_prop` for keys without a mapped attribute.
  const generic = (el, key, v) => {
    if (v instanceof Uint8Array || RESERVED.test(key)) return;
    if (key == "value" && str(v) && isInputEl(el)) return void (el.value !== v && (el.value = v));
    try {
      setAttr(el, key, v === true ? "" : v === false || v === null ? null : typeof v == "number" ? num(v) : "" + v);
    } catch {} // invalid attribute name: ignored like web-sys' Result
  };
  // Swaps the element for a new tag (`upgrade_dom_element_tag`), keeping attributes and children.
  const retag = (el, tag, wrap) => {
    const e = make(tag), n = el.n;
    for (const a of [...el.attributes]) e.setAttribute(a.name, a.value);
    const into = wrap ? e.appendChild(make("code")) : e, from = box(el);
    while (from.firstChild) into.appendChild(from.firstChild); // no spread: unbounded child counts
    el.replaceWith(e);
    n.wrap = wrap;
    e.n = n;
    nodes.set(n.id, e);
    return e;
  };

  // `apply_native_view_prop` (Custom nodes only): kind or NVNP props change state, tag and attributes.
  const nativeProp = (el, key, v) => {
    const n = el.n, m = n.raw;
    let nv = n.nv;
    if (key == A.NVE_NV_KIND_KEY) {
      if (!str(v)) return el;
      nv ??= nvNew(v);
      nv.kind = v;
      nvDefaults(nv);
      const p = m.get(A.NVE_NV_PROPS_KEY);
      if (p instanceof Uint8Array) nvProps(nv, p);
    } else {
      if (!(v instanceof Uint8Array)) return el;
      const k = m.get(A.NVE_NV_KIND_KEY);
      nv ??= nvNew(str(k) ? k : "");
      nvProps(nv, v);
    }
    n.nv = nv;
    if (nv.tag != el.localName) el = retag(el, nv.tag, false);
    nvSync(el, nv);
    return el;
  };

  const rawProp = (el, key, v, dirty, canvases) => {
    const n = el.n, d = DERIVED.find(([k, , kind]) => k == key && (kind === undefined || kind == n.kind));
    if (key == A.NVE_KEY_DRAW_LIST) {
      const d = drawBytes(v), count = walk(d);
      n.draw = count ? d : null;
      if (n.kind == A.NVE_COMP_SKIA_CANVAS) setAttr(el, "data-nve-draw-ops", count ? "" + count : null), canvases.add(el);
    } else if (isNativeKey(key)) {
      n.raw.set(key, v);
      if (n.kind == A.NVE_COMP_CUSTOM) dirty.add(nativeProp(el, key, v));
    } else if (RAW_CSS_SLOT.has(key)) {
      const slot = RAW_CSS_SLOT.get(key);
      n.rc[slot] = v === null ? undefined : rawCssValue(slot, v);
      dirty.add(el);
    } else {
      n.raw.set(key, v); // draw lists are kept decoded in `n.draw` only
      if (d) d[1](el, v);
      else generic(el, key, v);
      if (SEMANTIC.has(key) && el !== container && !n.nv) {
        const [tag, wrap] = semanticTag(n.kind, n.raw);
        if (tag != el.localName || wrap != n.wrap) dirty.add(retag(el, tag, wrap));
      }
    }
  };

  const mutate = (ops) => {
    const dirty = new Set(), canvases = new Set();
    let replaced = false;
    for (const [op, id, a, b, c] of ops) {
      let el = nodes.get(id);
      // The root is the host's container: never replaced, removed or re-parented.
      if (el === container && (op == A.NVE_OP_CREATE_NODE || op == A.NVE_OP_REMOVE_NODE));
      else if (op == A.NVE_OP_CREATE_NODE) {
        const old = el, nv = a == A.NVE_COMP_CUSTOM && b !== undefined ? nvDefaults(nvNew(b)) : null;
        el = node(make(nv ? nv.tag : A.NVE_COMP_HTML[a]), id, a, nv);
        if (nv) nvSync(el, nv);
        // Replaced in place: the parent keeps the id, the old subtree is pruned below.
        if (old) replaced = true, old.replaceWith(el);
        dirty.add(el);
        if (a == A.NVE_COMP_SKIA_CANVAS) canvases.add(el);
      } else if (!el);
      else if (op == A.NVE_OP_REMOVE_NODE) {
        el.remove();
        nodes.delete(id);
        nodes.get(parents.get(id))?.n.kids.delete(id);
        parents.delete(id);
      } else if (op == A.NVE_OP_SET_CHILDREN) {
        // Unknown ids, the root, repeats and the parent or its ancestors (a cycle) are skipped;
        // a child attached elsewhere moves here.
        const up = new Set(), kids = new Set();
        for (let p = id; p !== undefined && !up.has(p); p = parents.get(p)) up.add(p);
        for (const k of a) if (k != A.NVE_ROOT_NODE_ID && nodes.has(k) && !up.has(k)) kids.add(k);
        for (const k of el.n.kids) if (!kids.has(k) && parents.get(k) === id) parents.delete(k);
        for (const k of kids) {
          const p = parents.get(k);
          if (p !== id) nodes.get(p)?.n.kids.delete(k), parents.set(k, id);
        }
        el.n.kids = kids;
        const els = Array.from(kids, (k) => nodes.get(k)), t = el.n.text;
        reconcile(box(el), els, !els.length && t != null);
        if (!els.length && t != null && !isInputEl(el) && box(el).textContent !== t) box(el).textContent = t;
      } else if (op == A.NVE_OP_SET_TEXT) {
        // Text shows only while the node has no element children.
        el.n.text = a;
        if (isInputEl(el)) el.value !== a && (el.value = a);
        else if (!el.n.kids.size && box(el).textContent !== a) box(el).textContent = a;
      } else if (op == A.NVE_OP_SET_LAYOUT) {
        el.n.lay = a, el.n.w = b, el.n.h = c;
        dirty.add(el);
        if (el.n.kind == A.NVE_COMP_SKIA_CANVAS) canvases.add(el);
      } else if (op == A.NVE_OP_SET_STYLE) el.n.sty = a, dirty.add(el);
      else if (op == A.NVE_OP_SET_RAW_PROP) rawProp(el, a, b, dirty, canvases);
      else if (op == A.NVE_OP_DISPATCH_COMMAND) el.n.nv && nvCommand(el.n.nv, el, b) && nvSync(el, el.n.nv);
      else el.n.mask = a, dirty.add(el); // SetEventMask
    }
    // A replaced node invalidates its old subtree: drop everything unreachable from the root.
    if (replaced) {
      const seen = new Set(), stack = [A.NVE_ROOT_NODE_ID];
      while (stack.length) {
        const id = stack.pop(), e = nodes.get(id);
        if (e && !seen.has(id)) { seen.add(id); for (const k of e.n.kids) stack.push(k); } // no spread: unbounded
      }
      for (const [id, e] of nodes) if (!seen.has(id)) e.remove(), nodes.delete(id), parents.delete(id);
    }
    const live = (e) => nodes.get(e.n.id) === e;
    for (const e of dirty) if (live(e)) restyle(e);
    // Read every canvas rect before resizing any backing store: one forced layout per frame.
    const paints = [...canvases].filter((e) => live(e) && e.localName == "canvas").map((e) => [e, e.getBoundingClientRect()]);
    for (const [e, r] of paints) paint(e, r, win);
  };

  // Applies the frame at [ptr, ptr + len) in linear memory. Throws before any DOM mutation when
  // the frame is corrupt.
  // `ptr`/`len` are wasm i32/u32 results: pointers >= 2 GiB arrive negative and become unsigned.
  const apply = (ptr, len) => {
    if (!Number.isInteger(ptr) || !Number.isInteger(len)) fail("frame out of bounds");
    view();
    const [s, ops] = parse(u8, dv, ptr >>> 0, len >>> 0);
    surface = s;
    applying = true;
    try { mutate(ops); } finally {
      applying = false;
      if (queued.length) send(queued.splice(0));
    }
  };

  // ---- EventRing writer. Event: [nodeId, NativeEventKind, NveEventPayloadTag, ...payload] with
  // Point [x, y], Scroll/Layout [x, y, w, h], Text [string], Custom [name, Uint8Array]. ----
  // Point/Scroll/Layout payloads are contiguous f32 fields in tuple order (pinned by abi.test.mjs).
  const F32 = A.NVE_REC_POINT_SIZE / 2;
  const send = (evs) => {
    if (applying) return void queued.push(...evs);
    if (!evs.length) return;
    let cap = A.NVE_REC_EVENT_RING_SIZE;
    for (const [, , tag, ...p] of evs)
      cap += A.NVE_REC_EVENT_SIZE + (
        tag == A.NVE_EVENT_PAYLOAD_TEXT ? A.NVE_REC_TEXT_PAYLOAD_SIZE + 3 * p[0].length
        : tag == A.NVE_EVENT_PAYLOAD_CUSTOM ? A.NVE_REC_CUSTOM_PAYLOAD_SIZE + 3 * p[0].length + 4 + p[1].length
        : F32 * p.length);
    const start = host.events(cap), ts = BigInt(Math.floor(performance.now() * 1000));
    view();
    let o = start + A.NVE_REC_EVENT_RING_SIZE;
    const utf8 = (s, lenAt, lenSize) => {
      const n = te.encodeInto(s, u8.subarray(o + lenSize, start + cap)).written;
      lenSize == 2 ? dv.setUint16(lenAt, n, true) : dv.setUint32(lenAt, n, true);
      o += lenSize + n;
    };
    dv.setUint32(start + A.NVE_REC_EVENT_RING_COUNT, evs.length, true);
    for (const [id, kind, tag, ...p] of evs) {
      dv.setUint32(o + A.NVE_REC_EVENT_SURFACE_ID, surface, true);
      dv.setUint32(o + A.NVE_REC_EVENT_NODE_ID, id, true);
      dv.setBigUint64(o + A.NVE_REC_EVENT_TIMESTAMP_US, ts, true);
      u8[o + A.NVE_REC_EVENT_KIND] = kind;
      u8[o + A.NVE_REC_EVENT_PAYLOAD_TAG] = tag;
      o += A.NVE_REC_EVENT_SIZE;
      if (tag == A.NVE_EVENT_PAYLOAD_TEXT) utf8(p[0], o + A.NVE_REC_TEXT_PAYLOAD_LEN, A.NVE_REC_TEXT_PAYLOAD_SIZE);
      else if (tag == A.NVE_EVENT_PAYLOAD_CUSTOM) {
        utf8(p[0], o + A.NVE_REC_CUSTOM_PAYLOAD_NAME_LEN, A.NVE_REC_CUSTOM_PAYLOAD_SIZE);
        dv.setUint32(o, p[1].length, true);
        u8.set(p[1], o + 4);
        o += 4 + p[1].length;
      } else for (const v of p) dv.setFloat32(o, v, true), o += F32;
    }
    host.dispatch(o - start);
  };

  // ---- Delegated events: one listener per type on the container (`RootEventDelegator`) ----
  // Nearest node element (target included, container last) whose record passes `ok`.
  const find = (t, ok) => { for (; t; t = t === container ? null : t.parentNode) if (t.n && ok(t.n)) return t; };
  const isInput = (n) => n.kind == A.NVE_COMP_TEXT_INPUT;
  const value = (el) => (isInputEl(el) ? el.value : ""); // `dyn_ref::<HtmlInputElement>`, else ""
  const emit = (el, kind, tag, ...p) => el && send([[el.n.id, kind, tag, ...p]]);
  const imeBlocked = (e) => e.isComposing || e.keyCode == A.NVE_IME_PROCESS_KEY_CODE;
  const listeners = [
    ["click", (e) => {
      const el = find(e.target, (n) => n.mask & A.NVE_MASK_PRESS);
      if (el && !el.hasAttribute("disabled")) emit(el, A.NVE_EVENT_PRESS, A.NVE_EVENT_PAYLOAD_POINT, e.clientX, e.clientY);
    }],
    ["input", (e) => {
      const el = find(e.target, (n) => n.mask & A.NVE_MASK_TEXT_CHANGE);
      if (el && !el.n.comp) emit(el, A.NVE_EVENT_TEXT_CHANGE, A.NVE_EVENT_PAYLOAD_TEXT, value(el));
    }],
    ["keydown", (e) => {
      const el = find(e.target, isInput);
      if (!el || el.n.comp || imeBlocked(e) || e.key != "Enter" || e.shiftKey || e.metaKey || e.ctrlKey || e.altKey) return;
      e.preventDefault();
      e.stopPropagation();
      send([[A.NVE_ROOT_NODE_ID, A.NVE_EVENT_CUSTOM, A.NVE_EVENT_PAYLOAD_CUSTOM, "submit", te.encode(value(el))]]);
    }],
    ["focusin", (e) => emit(find(e.target, (n) => isInput(n) || n.mask & A.NVE_MASK_FOCUS), A.NVE_EVENT_FOCUS, A.NVE_EVENT_PAYLOAD_EMPTY)],
    ["focusout", (e) => emit(find(e.target, (n) => isInput(n) || n.mask & A.NVE_MASK_BLUR), A.NVE_EVENT_BLUR, A.NVE_EVENT_PAYLOAD_EMPTY)],
    ["scroll", (e) => {
      const t = e.target, n = t.n; // scroll does not bubble: only the scrolled node itself
      if (n && (n.kind == A.NVE_COMP_SCROLL_VIEW || n.mask & A.NVE_MASK_SCROLL))
        emit(t, A.NVE_EVENT_SCROLL, A.NVE_EVENT_PAYLOAD_SCROLL, t.scrollLeft, t.scrollTop, t.scrollWidth, t.scrollHeight);
    }, true],
    ["compositionstart", (e) => { const el = find(e.target, isInput); if (el) el.n.comp = true; }],
    ["compositionend", (e) => {
      const el = find(e.target, isInput);
      if (el) el.n.comp = false, emit(el, A.NVE_EVENT_TEXT_CHANGE, A.NVE_EVENT_PAYLOAD_TEXT, value(el));
    }],
  ];
  // Global shortcuts (Cmd/Ctrl+K, arrows, Enter, Escape) as NK1 `keydown` custom events.
  const onKey = (e) => {
    if (imeBlocked(e)) return;
    const k = e.key, cmdK = (e.metaKey || e.ctrlKey) && lc(k) == "k";
    if (!cmdK && !/^(ArrowUp|ArrowDown|Enter|Escape)$/.test(k)) return;
    if (cmdK) e.preventDefault();
    const key = te.encode(k), magic = A.NVE_KEYDOWN_MAGIC, data = new Uint8Array(A.NVE_REC_KEYDOWN_SIZE + key.length);
    for (let i = 0; i < magic.length; i++) data[A.NVE_REC_KEYDOWN_MAGIC + i] = magic.charCodeAt(i);
    data[A.NVE_REC_KEYDOWN_FLAGS] = (e.metaKey && A.NVE_KEYDOWN_META) | (e.ctrlKey && A.NVE_KEYDOWN_CTRL) | (e.shiftKey && A.NVE_KEYDOWN_SHIFT) | (e.altKey && A.NVE_KEYDOWN_ALT);
    data.set(key, A.NVE_REC_KEYDOWN_SIZE);
    send([[A.NVE_ROOT_NODE_ID, A.NVE_EVENT_CUSTOM, A.NVE_EVENT_PAYLOAD_CUSTOM, "keydown", data]]);
  };

  container.textContent = "";
  const root = node(container, A.NVE_ROOT_NODE_ID, A.NVE_COMP_ROOT);
  root.n.lay = ROOT_LAYOUT;
  restyle(root);
  for (const [t, fn, capture] of listeners) container.addEventListener(t, fn, capture);
  win.addEventListener("keydown", onKey);

  return {
    apply,
    send,
    nodes,
    destroy() {
      for (const [t, fn, capture] of listeners) container.removeEventListener(t, fn, capture);
      win.removeEventListener("keydown", onKey);
      nodes.clear();
    },
  };
}
