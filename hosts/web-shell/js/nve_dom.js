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

const td = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }); // keep a leading U+FEFF
const te = new TextEncoder();
const fail = (m) => { throw new Error("nve_dom: " + m); };

// `nve_abi::num::write_f64`: no exponent, <= 3 fractional digits, trailing zeros trimmed,
// non-finite -> "0", magnitudes beyond u64 saturate.
export const num = (v) => {
  if (!isFinite(v)) return "0";
  const s = Math.abs(v) * 1000 + 0.5;
  if (s < 1) return "0";
  let i, f;
  if (s < 2 ** 53) i = Math.floor(s / 1000), f = Math.floor(s) % 1000;
  else {
    const b = s >= 2 ** 64 ? 2n ** 64n - 1n : BigInt(s);
    i = b / 1000n, f = Number(b % 1000n);
  }
  return (v < 0 ? "-" : "") + i + (f ? "." + ("" + (1000 + f)).slice(1).replace(/0+$/, "") : "");
};

// Rust `str::trim` (Unicode White_Space) and `to_ascii_lowercase`.
const WS = "[\\t-\\r \\x85\\xa0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000]+";
const TRIM = new RegExp("^" + WS + "|" + WS + "$", "g");
const trim = (s) => s.replace(TRIM, "");
const lc = (s) => s.replace(/[A-Z]+/g, (c) => c.toLowerCase());
const str = (v) => typeof v == "string";

// `is_truthy_raw_prop`.
const truthy = (v) =>
  v === true || (str(v) ? !/^(|false|0|no|off)$/i.test(trim(v)) : typeof v == "bigint" ? v != 0n : typeof v == "number" && v != 0);

// ---- CSS (`MirrorElement::combined_css_into`) ----
const rgba = (u8, o) =>
  "rgba(" + u8[o + A.NVE_REC_COLOR_R] + "," + u8[o + A.NVE_REC_COLOR_G] + "," + u8[o + A.NVE_REC_COLOR_B] + "," +
  num(Math.fround(u8[o + A.NVE_REC_COLOR_A] / 255)) + ")";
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
  "background-color:" + rgba(u8, b + A.NVE_REC_SET_STYLE_BACKGROUND) + ";color:" + rgba(u8, b + A.NVE_REC_SET_STYLE_TEXT_COLOR) +
  ";border:" + px(dv, b + A.NVE_REC_SET_STYLE_BORDER_WIDTH) + " solid " + rgba(u8, b + A.NVE_REC_SET_STYLE_BORDER_COLOR) +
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

// ---- Raw CSS props (`RawStyleProps`): slot per key, emitted in slot order ----
const RAW_CSS = {
  "font-weight": 0, fontWeight: 0, font_weight: 0, "text-align": 1, textAlign: 1, text_align: 1,
  "box-shadow": 2, boxShadow: 2, box_shadow: 2, overflow: 3, resizeMode: 4, resize_mode: 4, objectFit: 4, "object-fit": 4,
};
const RAW_CSS_PROP = ["font-weight", "text-align", "box-shadow", "overflow", "object-fit"];
const RAW_CSS_DEFAULT = [/^(normal|400)$/i, /^(left|start)$/i, /^none$/i, /^visible$/i, /^$/];
const FIT_EXTRA = { fill: "fill", none: "none", "scale-down": "scale-down", scaledown: "scale-down" };
const fit = (v) => {
  if (str(v)) {
    const t = lc(trim(v)), m = A.NVE_RESIZE_NAME.indexOf(t);
    return m < 0 ? FIT_EXTRA[t] : A.NVE_RESIZE_CSS[m];
  }
  return typeof v == "bigint" && v >= 0n && v < 256n ? A.NVE_RESIZE_CSS[Number(v)] : undefined;
};
const rawCssValue = (slot, v) =>
  slot == 4 ? fit(v)
  : str(v) ? trim(v) || undefined
  : typeof v == "bigint" ? "" + v
  : typeof v == "number" && isFinite(v) ? num(v) : undefined;

// ---- Semantic HTML5 tags (`resolve_semantic_tag`) ----
const SEMANTIC = { accessibilityRole: 1, accessibility_role: 1, ariaLevel: 1, "aria-level": 1, aria_level: 1, href: 1 };
const ROLE_TAG = { navigation: "nav", main: "main", article: "article", complementary: "aside", banner: "header", contentinfo: "footer", code: "code" };
const I64_MIN = -(2n ** 63n), I64_MAX = 2n ** 63n - 1n;
const first = (m, keys) => { for (const k of keys) if (m.has(k)) return m.get(k); };
const level = (v) => {
  if (typeof v == "number" && isFinite(v)) v = Math.trunc(v);
  else if (str(v) && /^[+-]?\d+$/.test(trim(v))) v = BigInt(trim(v)), v = v < I64_MIN || v > I64_MAX ? 2 : v;
  else if (typeof v != "bigint") v = 2;
  return v < 1 ? 1 : v > 6 ? 6 : Number(v);
};
// -> [tag, wrapCode]
const semanticTag = (kind, m) => {
  const role = first(m, ["accessibilityRole", "accessibility_role"]);
  if (str(role)) {
    const r = lc(trim(role)), href = m.get("href");
    if (r == "heading") return ["h" + level(first(m, ["ariaLevel", "aria-level", "aria_level"])), false];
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
      if (i === at) col = d[o + i + A.NVE_REC_COLOR_A] ? rgba(d, o + i) : "";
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

// Canvas backing store at the element's CSS size (layout fallback) x clamped DPR, then the list.
const paint = (el, win) => {
  const n = el.n, r = el.getBoundingClientRect(), dp = win.devicePixelRatio;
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
    // A child that is an ancestor (cyclic SetChildren) throws HierarchyRequestError: skip it like
    // web-sys' ignored Result instead of aborting a half-applied frame.
    if (!keep.has(j)) try { box.insertBefore(kids[j], anchor); } catch { continue; }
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
        text(u16(b + A.NVE_REC_CREATE_NODE_NAME_LEN)); // custom name: validated, renders as its kind's tag
        r = [r];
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
      case A.NVE_OP_DISPATCH_COMMAND: // no DOM effect; validated only
        b = take(A.NVE_REC_DISPATCH_COMMAND_SIZE);
        text(u16(b + A.NVE_REC_DISPATCH_COMMAND_NAME_LEN));
        take(u32(take(4)));
        continue;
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

const A11Y = [
  ["aria-label", ["accessibilityLabel", "accessibility_label"]], ["role", ["accessibilityRole", "accessibility_role"]],
  ["aria-description", ["accessibilityHint", "accessibility_hint"]],
];
const SECURE = ["secureTextEntry", "secure_text_entry"], READONLY = ["readOnly", "read_only", "readonly"];
const IMAGE_ATTR = { src: 1, uri: 1, alt: 1 };
const DRAW_KEY = { drawList: 1, draw_list: 1 };
// Keys whose attributes derive from the whole raw-prop map (`map_a11y_or_input_attr`).
const MAPPED = { disabled: 1, readOnly: 1, read_only: 1, readonly: 1 };
for (const [, keys] of A11Y) for (const k of keys) MAPPED[k] = 1;

export function createDom(container, host) {
  const doc = container.ownerDocument, win = doc.defaultView, mem = host.memory;
  const nodes = new Map(); // NodeId -> element; element.n = node record
  let u8, dv, surface = 1, applying = false, queued = []; // surface: `WebBackend::new()` default until a frame names one
  const view = () => { if (u8?.buffer !== mem.buffer) u8 = new Uint8Array(mem.buffer), dv = new DataView(mem.buffer); };

  const setAttr = (el, k, v) => { if (v == null) el.removeAttribute(k); else if (el.getAttribute(k) !== v) el.setAttribute(k, v); };
  const node = (el, id, kind) => {
    el.n = { id, kind, mask: 0, lay: DEFAULT_LAYOUT, sty: DEFAULT_STYLE, css: null, raw: new Map(), rc: [], kids: [], p: 0, text: null, wrap: false, draw: null, w: 0, h: 0, comp: false };
    el.setAttribute("data-nve-id", "" + id);
    nodes.set(id, el);
    return el;
  };
  const box = (el) => (el.n.wrap ? el.firstChild : el);
  const restyle = (el) => {
    const n = el.n;
    let css = kindCss(n.kind, n.mask) + n.lay + n.sty;
    n.rc.forEach((v, i) => { if (v !== undefined && !RAW_CSS_DEFAULT[i].test(v)) css += RAW_CSS_PROP[i] + ":" + v + ";"; });
    if (n.css !== css) el.style.cssText = n.css = css;
  };
  // Attributes derived from the raw-prop map, exactly as `fmt_html_into` reads them.
  const derive = (el) => {
    const n = el.n, m = n.raw, nonEmpty = (v) => (str(v) && v ? v : null);
    if (n.kind == A.NVE_COMP_IMAGE) {
      const src = first(m, ["src", "uri"]), alt = m.get("alt");
      setAttr(el, "src", str(src) ? src : null);
      setAttr(el, "alt", str(alt) ? alt : null);
    }
    for (const [attr, keys] of A11Y) setAttr(el, attr, nonEmpty(first(m, keys)));
    const off = truthy(m.get("disabled"));
    setAttr(el, "disabled", off ? "" : null);
    setAttr(el, "aria-disabled", off ? "true" : null);
    if (n.kind == A.NVE_COMP_TEXT_INPUT) setAttr(el, "type", truthy(first(m, SECURE)) ? "password" : null);
    setAttr(el, "readonly", truthy(first(m, READONLY)) ? "" : null);
  };
  // `sync_dom_raw_prop` for keys without a mapped attribute.
  const generic = (el, key, v) => {
    if (v instanceof Uint8Array) return;
    if (key == "value" && str(v) && el.n.kind == A.NVE_COMP_TEXT_INPUT) return void (el.value !== v && (el.value = v));
    try {
      setAttr(el, key, v === true ? "" : v === false || v === null ? null : typeof v == "number" ? num(v) : "" + v);
    } catch {} // invalid attribute name: ignored like web-sys' Result
  };
  // Swaps the element for a new tag (`upgrade_dom_element_tag`), keeping attributes and children.
  const retag = (el, tag, wrap) => {
    const e = doc.createElement(tag), n = el.n;
    for (const a of [...el.attributes]) e.setAttribute(a.name, a.value);
    const into = wrap ? e.appendChild(doc.createElement("code")) : e;
    into.append(...box(el).childNodes);
    el.replaceWith(e);
    n.wrap = wrap;
    e.n = n;
    nodes.set(n.id, e);
    return e;
  };

  const rawProp = (el, key, v, dirty, canvases) => {
    const n = el.n;
    n.raw.set(key, v);
    if (DRAW_KEY[key]) {
      const d = drawBytes(v), count = walk(d);
      n.draw = count ? d : null;
      if (n.kind == A.NVE_COMP_SKIA_CANVAS) setAttr(el, "data-nve-draw-ops", count ? "" + count : null), canvases.add(el);
    } else if (key in RAW_CSS) {
      n.rc[RAW_CSS[key]] = v === null ? undefined : rawCssValue(RAW_CSS[key], v);
      dirty.add(el);
    } else {
      if (MAPPED[key] || (n.kind == A.NVE_COMP_TEXT_INPUT && SECURE.includes(key)) || (n.kind == A.NVE_COMP_IMAGE && IMAGE_ATTR[key])) derive(el);
      else generic(el, key, v);
      if (SEMANTIC[key]) {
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
      if (op == A.NVE_OP_CREATE_NODE) {
        if (el) replaced = true, el.remove();
        el = node(doc.createElement(A.NVE_COMP_HTML[a]), id, a);
        dirty.add(el);
        if (a == A.NVE_COMP_SKIA_CANVAS) canvases.add(el);
      } else if (!el);
      else if (op == A.NVE_OP_REMOVE_NODE) {
        el.remove();
        nodes.delete(id);
        const p = nodes.get(el.n.p);
        if (p) p.n.kids = p.n.kids.filter((k) => k != id);
      } else if (op == A.NVE_OP_SET_CHILDREN) {
        el.n.kids = a;
        const kids = [...new Set(a.map((k) => nodes.get(k)).filter(Boolean))];
        for (const k of kids) k.n.p = id;
        reconcile(box(el), kids, !kids.length && el.n.text != null);
      } else if (op == A.NVE_OP_SET_TEXT) {
        el.n.text = a;
        if (el.n.kind == A.NVE_COMP_TEXT_INPUT) el.value !== a && (el.value = a);
        else if (box(el).textContent !== a) box(el).textContent = a;
      } else if (op == A.NVE_OP_SET_LAYOUT) {
        el.n.lay = a, el.n.w = b, el.n.h = c;
        dirty.add(el);
        if (el.n.kind == A.NVE_COMP_SKIA_CANVAS) canvases.add(el);
      } else if (op == A.NVE_OP_SET_STYLE) el.n.sty = a, dirty.add(el);
      else if (op == A.NVE_OP_SET_RAW_PROP) rawProp(el, a, b, dirty, canvases);
      else el.n.mask = a, dirty.add(el); // SetEventMask
    }
    // A replaced node invalidates its old subtree: drop everything unreachable from the root.
    if (replaced) {
      const seen = new Set(), stack = [A.NVE_ROOT_NODE_ID];
      while (stack.length) { const id = stack.pop(), e = nodes.get(id); if (e && !seen.has(id)) seen.add(id), stack.push(...e.n.kids); }
      for (const [id, e] of nodes) if (!seen.has(id)) e.remove(), nodes.delete(id);
    }
    const live = (e) => nodes.get(e.n.id) === e;
    for (const e of dirty) if (live(e)) restyle(e);
    for (const e of canvases) if (live(e) && e.n.kind == A.NVE_COMP_SKIA_CANVAS) paint(e, win);
  };

  // Applies the frame at [ptr, ptr + len) in linear memory. Throws before any DOM mutation when
  // the frame is corrupt.
  const apply = (ptr, len) => {
    view();
    const [s, ops] = parse(u8, dv, ptr, len);
    surface = s;
    applying = true;
    try { mutate(ops); } finally { applying = false; }
    if (queued.length) send(queued.splice(0));
  };

  // ---- EventRing writer. Event: [nodeId, NativeEventKind, NveEventPayloadTag, ...payload] with
  // Point [x, y], Scroll/Layout [x, y, w, h], Text [string], Custom [name, Uint8Array]. ----
  const FLOATS = {
    [A.NVE_EVENT_PAYLOAD_POINT]: [A.NVE_REC_POINT_SIZE, A.NVE_REC_POINT_X, A.NVE_REC_POINT_Y],
    [A.NVE_EVENT_PAYLOAD_SCROLL]: [A.NVE_REC_SCROLL_PAYLOAD_SIZE, A.NVE_REC_SCROLL_PAYLOAD_X, A.NVE_REC_SCROLL_PAYLOAD_Y, A.NVE_REC_SCROLL_PAYLOAD_CONTENT_WIDTH, A.NVE_REC_SCROLL_PAYLOAD_CONTENT_HEIGHT],
    [A.NVE_EVENT_PAYLOAD_LAYOUT]: [A.NVE_REC_LAYOUT_PAYLOAD_SIZE, A.NVE_REC_LAYOUT_PAYLOAD_X, A.NVE_REC_LAYOUT_PAYLOAD_Y, A.NVE_REC_LAYOUT_PAYLOAD_WIDTH, A.NVE_REC_LAYOUT_PAYLOAD_HEIGHT],
  };
  const send = (evs) => {
    if (applying) return void queued.push(...evs);
    if (!evs.length) return;
    let cap = A.NVE_REC_EVENT_RING_SIZE;
    for (const [, , tag, x, y] of evs) {
      cap += A.NVE_REC_EVENT_SIZE + (FLOATS[tag]?.[0] ?? 0);
      if (tag == A.NVE_EVENT_PAYLOAD_TEXT) cap += A.NVE_REC_TEXT_PAYLOAD_SIZE + 3 * x.length;
      if (tag == A.NVE_EVENT_PAYLOAD_CUSTOM) cap += A.NVE_REC_CUSTOM_PAYLOAD_SIZE + 3 * x.length + 4 + y.length;
    }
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
      const fl = FLOATS[tag];
      if (fl) { fl.slice(1).forEach((off, i) => dv.setFloat32(o + off, p[i], true)); o += fl[0]; }
      else if (tag == A.NVE_EVENT_PAYLOAD_TEXT) utf8(p[0], o + A.NVE_REC_TEXT_PAYLOAD_LEN, A.NVE_REC_TEXT_PAYLOAD_SIZE);
      else if (tag == A.NVE_EVENT_PAYLOAD_CUSTOM) {
        utf8(p[0], o + A.NVE_REC_CUSTOM_PAYLOAD_NAME_LEN, A.NVE_REC_CUSTOM_PAYLOAD_SIZE);
        dv.setUint32(o, p[1].length, true);
        u8.set(p[1], o + 4);
        o += 4 + p[1].length;
      }
    }
    host.dispatch(o - start);
  };

  // ---- Delegated events: one listener per type on the container (`RootEventDelegator`) ----
  // Nearest node element (target included, container last) whose record passes `ok`.
  const find = (t, ok) => { for (; t; t = t === container ? null : t.parentNode) if (t.n && ok(t.n)) return t; };
  const isInput = (n) => n.kind == A.NVE_COMP_TEXT_INPUT;
  const value = (el) => (isInput(el.n) ? el.value : "");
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
