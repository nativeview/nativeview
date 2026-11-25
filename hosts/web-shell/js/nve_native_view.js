// Host-side `NativeView` mount adapters for `ComponentKind::Custom` nodes, ported from
// `nve_backend_web::native_view`: validated `NVNP` prop / `NVNC` command decoding, CSS
// `BlurSurface`, sandboxed `WebView` <iframe>, `VideoPlayer` <video> and allowlisted
// `"web.<tag>"` DOM passthrough with URL/attribute safety. Attributes follow `render_html()`
// (`write_native_view_html_attrs`); every wire number comes from the generated tables.
import * as A from "./nve_dom_abi.generated.js";
import { lc, num, rgba, td, trim } from "./nve_util.js";

const T = { BLUR: 1, WEB: 2, VIDEO: 3, EL: 4 }; // decoded view types
const isKind = (k, a, b) => k == a || k == b;
const isBlur = (k) => isKind(k, A.NVE_NV_KIND_BLUR, A.NVE_NV_KIND_BLUR_ALIAS);
const isWeb = (k) => isKind(k, A.NVE_NV_KIND_WEB_VIEW, A.NVE_NV_KIND_WEB_VIEW_ALIAS);
const isVideo = (k) => isKind(k, A.NVE_NV_KIND_VIDEO, A.NVE_NV_KIND_VIDEO_ALIAS);
export const KIND_KEYS = [A.NVE_NV_KIND_KEY, A.NVE_NV_KIND_KEY_ALIAS];
export const PROPS_KEYS = [A.NVE_NV_PROPS_KEY, A.NVE_NV_PROPS_KEY_ALIAS];
export const isNativeKey = (k) => KIND_KEYS.includes(k) || PROPS_KEYS.includes(k);

// ---- Safety policy (`is_safe_web_url`, `is_safe_web_attr`, `validate_web_element_tag`) ----
export const safeUrl = (url) => {
  const t = trim(url);
  if (!t) return false;
  const s = lc(t.replace(/[\0-\x20\x7f]/g, "")); // ASCII control + whitespace removed
  if (A.NVE_UNSAFE_SCHEME_NAME.some((p) => s.startsWith(p))) return false;
  if (s.startsWith("https://") || s.startsWith("http://") || s == "about:blank") return true;
  const sep = s.search(/[/?#]/);
  return !s.slice(0, sep < 0 ? s.length : sep).includes(":");
};
export const safeAttr = (name, value) => {
  if (name.length > A.NVE_NV_MAX_ATTR_NAME_LEN || !/^[A-Za-z][\w:-]*$/.test(name)) return false;
  const l = lc(name);
  if (l.startsWith("on") || l == "srcdoc" || l == "data-nve-id") return false;
  return !A.NVE_URL_ATTR_NAME.includes(l) || safeUrl(value);
};
// Allowlisted built-in tag or valid custom-element name, else null.
export const webTag = (t) =>
  A.NVE_WEB_TAG_NAME.includes(t) ||
  (t.length >= 3 && t.length <= A.NVE_NV_MAX_CUSTOM_TAG_LEN && /^[a-z][a-z0-9._-]*[a-z0-9._]$/.test(t) && t.includes("-") &&
    !A.NVE_RESERVED_TAG_NAME.includes(t))
    ? t : null;

// ---- NVNP / NVNC decoding: throws (any value) on every `NativeViewCodecError` ----
const bad = () => { throw 0; };
const reader = (u8) => {
  const dv = new DataView(u8.buffer, u8.byteOffset, u8.length);
  let p = 0;
  const take = (n) => (p + n > u8.length ? bad() : (p += n) - n);
  const bytes = () => { const n = dv.getUint32(take(4), true); return u8.subarray(take(n), p); };
  const text = () => { try { return td.decode(bytes()); } catch (e) { if (e === 0) throw e; bad(); } };
  // Fixed header at offset 0: `size` bytes, ASCII `magic` first, version byte at `versionAt`.
  const header = (magic, version, size, versionAt) => {
    take(size);
    for (let i = 0; i < magic.length; i++) if (u8[i] != magic.charCodeAt(i)) bad();
    if (u8[versionAt] != version) bad();
  };
  // Tagged value -> [tag, value].
  const value = () => {
    const t = u8[take(1)];
    const v =
      t == A.NVE_NV_VAL_NULL ? null
      : t == A.NVE_NV_VAL_BOOL ? (u8[p] > 1 ? bad() : u8[take(1)] == 1)
      : t == A.NVE_NV_VAL_U32 ? dv.getUint32(take(4), true)
      : t == A.NVE_NV_VAL_I64 ? dv.getBigInt64(take(8), true)
      : t == A.NVE_NV_VAL_U64 ? dv.getBigUint64(take(8), true)
      : t == A.NVE_NV_VAL_F32 ? dv.getFloat32(take(4), true)
      : t == A.NVE_NV_VAL_F64 ? dv.getFloat64(take(8), true)
      : t == A.NVE_NV_VAL_STR ? text()
      : t == A.NVE_NV_VAL_BYTES ? bytes()
      : bad();
    return [t, v];
  };
  return { dv, u8, take, text, header, value, left: () => u8.length - p, end: () => p == u8.length || bad() };
};

// `NativePropDecoder::decode`: Map id -> [tag, value] (first occurrence wins).
export const decodeProps = (u8) => {
  const r = reader(u8), f = new Map();
  r.header(A.NVE_NV_PROPS_MAGIC, A.NVE_NV_PROPS_VERSION, A.NVE_REC_NATIVE_PROPS_SIZE, A.NVE_REC_NATIVE_PROPS_VERSION);
  const n = r.dv.getUint16(A.NVE_REC_NATIVE_PROPS_FIELD_COUNT, true);
  if (n > A.NVE_NV_MAX_PROP_FIELDS || n > Math.floor(r.left() / 3)) bad();
  for (let i = 0; i < n; i++) {
    const id = r.dv.getUint16(r.take(2), true), v = r.value();
    if (!f.has(id)) f.set(id, v);
  }
  r.end();
  return f;
};

// `NativeCommandDecoder::decode` -> [opcode, [[tag, value], ...]].
export const decodeCommand = (u8) => {
  const r = reader(u8);
  r.header(A.NVE_NV_CMD_MAGIC, A.NVE_NV_CMD_VERSION, A.NVE_REC_NATIVE_COMMAND_SIZE, A.NVE_REC_NATIVE_COMMAND_VERSION);
  const op = r.dv.getUint16(A.NVE_REC_NATIVE_COMMAND_OPCODE, true), n = u8[A.NVE_REC_NATIVE_COMMAND_ARG_COUNT];
  if (n > A.NVE_NV_MAX_CMD_ARGS || n > r.left()) bad();
  const args = Array.from({ length: n }, r.value);
  r.end();
  return [op, args];
};

// Typed field / argument access (`require(..)?.as_*()`).
const as = (v, tag) => (v && v[0] == tag ? v[1] : bad());
const field = (f, id, tag) => as(f.get(id), tag);
const optU32 = (v) => (v?.[0] == A.NVE_NV_VAL_NULL ? null : as(v, A.NVE_NV_VAL_U32));

// `format_blur_css` (f32 arithmetic; the tint is 0xRRGGBBAA).
const blurCss = (m, intensity, tint) => {
  const k = isFinite(intensity) ? Math.min(Math.max(intensity, 0), 1) : 1, f = Math.fround;
  const px = num(f(Math.round(f(f(+A.NVE_BLUR_PX[m] * k) * 100)) / 100)) + "px);";
  return "backdrop-filter:blur(" + px + "-webkit-backdrop-filter:blur(" + px + "background-color:" +
    (tint == null ? "rgba(255,255,255," + A.NVE_BLUR_ALPHA[m] + ")" : rgba(tint >>> 24, (tint >> 16) & 255, (tint >> 8) & 255, tint & 255)) + ";";
};

// Per-node state (`NativeViewNodeState`): kind, resolved tag, decoded view, extra CSS, URL.
export const nvNew = (kind) => ({ kind, tag: "div", d: null, css: "", url: null, applied: [] });

// `resolve_kind_defaults`.
export const nvDefaults = (nv) => {
  const k = nv.kind;
  if (isBlur(k)) {
    nv.tag = "div";
    nv.css ||= blurCss(A.NVE_BLUR_REGULAR, 1, null);
  } else nv.tag = isWeb(k) ? "iframe" : isVideo(k) ? "video"
    : (k.startsWith(A.NVE_NV_WEB_ELEMENT_PREFIX) && webTag(k.slice(A.NVE_NV_WEB_ELEMENT_PREFIX.length))) || "div";
  return nv;
};

// `apply_nvnp_to_state`: an undecodable buffer or a field of the wrong type changes nothing.
export const nvProps = (nv, bytes) => {
  const k = nv.kind, B = A.NVE_NV_VAL_BOOL, S = A.NVE_NV_VAL_STR;
  try {
    const f = decodeProps(bytes);
    if (isBlur(k)) {
      const m = field(f, A.NVE_BLUR_FIELD_MATERIAL, A.NVE_NV_VAL_U32);
      if (A.NVE_BLUR_PX[m] == null) bad();
      const css = blurCss(m, field(f, A.NVE_BLUR_FIELD_INTENSITY, A.NVE_NV_VAL_F32), optU32(f.get(A.NVE_BLUR_FIELD_TINT) ?? bad()));
      Object.assign(nv, { css, d: { t: T.BLUR }, tag: "div" });
    } else if (isWeb(k)) {
      const url = field(f, A.NVE_WEBVIEW_FIELD_URL, S), bf = field(f, A.NVE_WEBVIEW_FIELD_ALLOWS_BACK_FORWARD, B);
      Object.assign(nv, { url: safeUrl(url) ? url : null, d: { t: T.WEB, bf }, tag: "iframe", css: "" });
    } else if (isVideo(k)) {
      const [src, autoplay, muted, loop, controls] = [
        [A.NVE_VIDEO_FIELD_SOURCE_URI, S], [A.NVE_VIDEO_FIELD_AUTOPLAY, B], [A.NVE_VIDEO_FIELD_MUTED, B],
        [A.NVE_VIDEO_FIELD_LOOPING, B], [A.NVE_VIDEO_FIELD_CONTROLS, B],
      ].map(([id, t]) => field(f, id, t));
      Object.assign(nv, { d: { t: T.VIDEO, src, autoplay, muted, loop, controls }, tag: "video", css: "" });
    } else if (k.startsWith(A.NVE_NV_WEB_ELEMENT_PREFIX)) {
      const tag = field(f, A.NVE_WEB_ELEMENT_FIELD_TAG, S), n = field(f, A.NVE_WEB_ELEMENT_FIELD_ATTR_COUNT, A.NVE_NV_VAL_U32);
      const raw = field(f, A.NVE_WEB_ELEMENT_FIELD_ATTRS, A.NVE_NV_VAL_BYTES), r = reader(raw), attrs = [];
      if (n > Math.floor(raw.length / 8)) bad();
      for (let i = 0; i < n; i++) { const kv = [r.text(), r.text()]; if (safeAttr(...kv)) attrs.push(kv); }
      r.end();
      const t = webTag(tag);
      Object.assign(nv, { tag: t ?? "div", d: t ? { t: T.EL, attrs } : null, css: "" });
    }
  } catch (e) {
    if (e !== 0) throw e;
  }
};

// Attributes in `render_html()` order; a null value is a boolean (bare) attribute. An undecoded
// web view also carries a URL it navigated to (the live backend sets it; `render_html` omits it).
export const nvAttrs = (nv) => {
  const d = nv.d, out = [["data-nve-native-kind", nv.kind]];
  if (d ? d.t == T.WEB : isWeb(nv.kind)) {
    out.push(["sandbox", A.NVE_NV_WEBVIEW_SANDBOX], ["referrerpolicy", A.NVE_NV_WEBVIEW_REFERRER_POLICY]);
    if (nv.url != null && safeUrl(nv.url)) out.push(["src", nv.url]);
  } else if (d?.t == T.VIDEO) {
    if (safeUrl(d.src)) out.push(["src", d.src]);
    for (const k of ["autoplay", "muted", "loop", "controls"]) if (d[k]) out.push([k, null]);
    out.push(["playsinline", null]);
  } else if (d?.t == T.EL) out.push(...d.attrs);
  return out;
};

// Applies `nvAttrs` to the element, removing attributes a previous state applied.
export const nvSync = (el, nv) => {
  const want = nvAttrs(nv), names = want.map((a) => a[0]);
  for (const k of nv.applied) if (!names.includes(k)) el.removeAttribute(k);
  for (const [k, v] of want) if (el.getAttribute(k) !== (v ?? "")) el.setAttribute(k, v ?? "");
  nv.applied = names;
  if (nv.d?.t == T.VIDEO) el.muted = nv.d.muted;
};

const attempt = (fn) => { try { fn(); } catch {} };
// `dispatch_native_view_command`; returns true when the attributes need a resync (navigation).
export const nvCommand = (nv, el, payload) => {
  let op, args;
  try { [op, args] = decodeCommand(payload); } catch (e) { if (e !== 0) throw e; return false; }
  const arg = (n, tag) => (args.length == n ? (n ? as(args[0], tag) : null) : bad());
  const win = () => el.contentWindow;
  try {
    if (isWeb(nv.kind)) {
      const bf = nv.d?.t != T.WEB || nv.d.bf;
      if (op == A.NVE_WEBVIEW_CMD_NAVIGATE) {
        const url = arg(1, A.NVE_NV_VAL_STR);
        return safeUrl(url) && ((nv.url = url), true);
      }
      if (op == A.NVE_WEBVIEW_CMD_EVALUATE_SCRIPT) return arg(1, A.NVE_NV_VAL_STR), false; // never executed
      if (op < A.NVE_WEBVIEW_CMD_RELOAD || op > A.NVE_WEBVIEW_CMD_GO_FORWARD) bad();
      arg(0);
      if (op == A.NVE_WEBVIEW_CMD_RELOAD) attempt(() => (win()?.location ? win().location.reload() : el.setAttribute("src", el.getAttribute("src"))));
      else if (bf) attempt(() => win()?.history[op == A.NVE_WEBVIEW_CMD_GO_BACK ? "back" : "forward"]());
    } else if (isVideo(nv.kind)) {
      if (op == A.NVE_VIDEO_CMD_PLAY) arg(0), attempt(() => el.play?.()?.catch?.(() => {}));
      else if (op == A.NVE_VIDEO_CMD_PAUSE) arg(0), attempt(() => el.pause?.());
      else if (op == A.NVE_VIDEO_CMD_SEEK_MS) { const ms = arg(1, A.NVE_NV_VAL_U64); attempt(() => (el.currentTime = Number(ms) / 1000)); }
      else if (op == A.NVE_VIDEO_CMD_SET_VOLUME) {
        const v = arg(1, A.NVE_NV_VAL_F32);
        if (isFinite(v)) attempt(() => (el.volume = Math.min(Math.max(v, 0), 1)));
      } else bad();
    }
  } catch (e) {
    if (e !== 0) throw e;
  }
  return false;
};
