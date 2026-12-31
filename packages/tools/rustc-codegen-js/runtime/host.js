// The string sink
// ---------------------------------------------------------------------------
//
// Building a `String` a character at a time through the heap works, but it
// spends an array element per byte and a UTF-8 encode per push. A sink is the
// direct route: a host-side string builder a `fmt::Write` implementation can
// push into, and one string at the end.
//
// The handle is an index rather than the builder itself, so the whole surface
// is `usize`-shaped and an `extern "C"` declaration can name it.
globalThis.__rt._sinks = [];

// sb_new() -> handle
globalThis.__rt.sb_new = () => {
  globalThis.__rt._sinks.push("");
  return globalThis.__rt._sinks.length - 1;
};

// sb_push(h, s): appends a `&str`, which is already a JavaScript string.
globalThis.__rt.sb_push = (h, s) => {
  globalThis.__rt._sinks[h] += s;
};

// sb_push_char(h, c): appends a `char`, which is a code point number.
globalThis.__rt.sb_push_char = (h, c) => {
  globalThis.__rt._sinks[h] += String.fromCodePoint(c);
};

// sb_take(h) -> string: the finished string, and the handle is spent.
globalThis.__rt.sb_take = (h) => {
  const text = globalThis.__rt._sinks[h];
  globalThis.__rt._sinks[h] = "";
  return text;
};

// ---------------------------------------------------------------------------
// Host collections
// ---------------------------------------------------------------------------
//
// `nativeview_js_host::collections::{HashMap, HashSet}` are one host `Map` each, and
// these are the whole of what they reach for. `hashbrown` cannot be compiled by
// this backend -- it scans sixteen control bytes as one wide integer and holds
// two element granularities in one allocation, and a heap block here is a
// JavaScript array of one element type -- so the table is the engine's.
//
// A map value is NOT the Rust value: it is the `Option<V>` object holding it,
// built on the Rust side. So nothing below knows what a Rust value looks like,
// `map_get` of a present key is always an object, and `insert`/`remove` move the
// old value out with `Option::replace`/`Option::take`. See CONTRACT.md, "Host
// collections".
//
// A key is a JavaScript value the `Map` compares with SameValueZero: a number, a
// BigInt, a boolean or a string. The backend refuses anything else at the call
// site, so nothing here validates.

// map_new() -> Map: the map IS the value; nothing frees it but the collector.
globalThis.__rt.map_new = () => new Map();

// map_len(m) -> number
globalThis.__rt.map_len = (m) => m.size;

// map_clear(m)
globalThis.__rt.map_clear = (m) => {
  m.clear();
};

// map_has(m, k) -> boolean
globalThis.__rt.map_has = (m, k) => m.has(k);

// map_set(m, k, v)
globalThis.__rt.map_set = (m, k, v) => {
  m.set(k, v);
};

// map_get(m, k) -> the stored `Option<V>` object. Only ever called for a key the
// caller has already tested with `map_has`.
globalThis.__rt.map_get = (m, k) => m.get(k);

// map_del(m, k)
globalThis.__rt.map_del = (m, k) => {
  m.delete(k);
};

// map_keys(m) -> `&[K]`: a snapshot of the keys, as a fat slice over a fresh
// array. Fresh because it is a snapshot: the map may change afterwards and the
// array must not notice.
globalThis.__rt.map_keys = (m) => {
  const keys = Array.from(m.keys());
  return { buf: keys, off: 0, len: keys.length };
};

// ---------------------------------------------------------------------------
// Keyed rows
// ---------------------------------------------------------------------------
//
// The row cache behind `view_abi::push_keyed`. A view's `for` is an eager Rust
// loop, so every row is built on every render; what a key buys is that a row
// whose key was seen before contributes the NODE it contributed last time. So
// reordering a list moves the existing nodes instead of replacing them, and
// whatever DOM state they carry (focus, scroll, a playing video) survives.
//
// One cache per loop, identified by the `site` the emitter numbers the
// `push_keyed` call with, so two loops never share rows. The cache is keyed by
// the key's text, which is what `view_abi::push_keyed` documents.
//
// The freshly built row of a cached key is DISCARDED, which is the cost of
// keying an eager loop and is documented as a delta against the runtime's own
// `_$mapArray`. The cache is not pruned: a key that stops appearing keeps its
// node alive until the program ends. Both are why this is called pragmatic.
globalThis.__rt._keyed = new Map();

// keyed_row(site, key, node) -> node: the row this key contributed last time,
// or `node`, which becomes that row.
globalThis.__rt.keyed_row = (site, key, node) => {
  let rows = globalThis.__rt._keyed.get(site);
  if (rows === undefined) {
    rows = new Map();
    globalThis.__rt._keyed.set(site, rows);
  }
  const seen = rows.get(key);
  if (seen !== undefined) {
    return seen;
  }
  rows.set(key, node);
  return node;
};

// ---------------------------------------------------------------------------
// The executor (view-abi's `microtask` and `on_settled`)
// ---------------------------------------------------------------------------
//
// The whole JavaScript half of running a Rust `Future` inside an island. The
// poll loop, the task table and the owner policy are Rust, in `view-async`,
// because a loop on this side would have to call a monomorphized
// `Future::poll` through a `&mut F` and the value model hands out neither.
// What is left is a scheduler and a promise bridge, and both are three lines.

// microtask(f): runs `f` after the current call stack unwinds and before the
// browser paints.
//
// `queueMicrotask` rather than a timer: the pinned runtime's own deferral is a
// microtask (`runHydrationEvents`), and a task woken during an update pass
// should resume in the same frame that woke it.
globalThis.__rt.microtask = (f) => {
  queueMicrotask(f);
};

// settled(value, f): calls `f(x, ok)` when `value` settles.
//
// The thenable test is `typeof v.then === "function"` and NOT the runtime's own
// `"then" in v`. Upstream's is a property test, so a thenable whose `then` is
// inherited or is not callable passes it and then throws where it is called;
// this one refuses to call what is not callable. The difference is recorded in
// CONTRACT-DOM 14.9 and this is the safer half of it, which matters more here
// because the value comes from a declared interface rather than from a fetcher
// the runtime wrote.
//
// A non-thenable settles IMMEDIATELY and successfully, so awaiting a plain
// value works and costs one microtask. It is not called synchronously: a future
// that resolved without suspending would otherwise run inside its own first
// poll, which is the one place an executor must not run user code.
//
// The rejection arm delivers the reason as a value with `ok === false` rather
// than letting it stay a rejection. The pinned runtime has no asynchronous
// error path at all -- `catchError` and `ErrorBoundary` are synchronous
// try/catch -- so a rejection reaches nothing and becomes a host-level
// unhandled rejection (CONTRACT-DOM 14.4). Handing it to `f` puts it back
// inside the poll, where Rust sees an `Err`.
globalThis.__rt.settled = (value, f) => {
  if (value !== null && value !== undefined && typeof value.then === "function") {
    value.then(
      (x) => f(x, true),
      (e) => f(e, false)
    );
    return;
  }
  queueMicrotask(() => f(value, true));
};

// Base64 helpers, standard C libm externs (`std::f32`/`std::f64`), and 64-bit integer reads.
globalThis.__rt.b64 = (s) => {
  if (typeof Uint8Array.fromBase64 === "function") return Uint8Array.fromBase64(s);
  const bin = atob(s);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
};

globalThis.__rt.b64a = (s) => {
  const u = globalThis.__rt.b64(s);
  const n = u.length;
  const out = new Array(n);
  for (let i = 0; i < n; i++) out[i] = u[i];
  return out;
};

(() => {
  const rt = globalThis.__rt;
  const f = Math.fround;
  const pow = (x, y) => (x === 1 || (x === -1 && Math.abs(y) === Infinity) ? 1 : x ** y);
  const libm = {
    sin: Math.sin, cos: Math.cos, tan: Math.tan,
    asin: Math.asin, acos: Math.acos, atan: Math.atan, atan2: Math.atan2,
    sinh: Math.sinh, cosh: Math.cosh, tanh: Math.tanh,
    asinh: Math.asinh, acosh: Math.acosh, atanh: Math.atanh,
    exp: Math.exp, exp2: (x) => 2 ** x, expm1: Math.expm1,
    log: Math.log, log2: Math.log2, log10: Math.log10, log1p: Math.log1p,
    pow, cbrt: Math.cbrt, hypot: Math.hypot, sqrt: Math.sqrt,
    fabs: Math.abs, floor: Math.floor, ceil: Math.ceil, trunc: Math.trunc,
    round: (x) => (x < 0 ? -Math.round(-x) : Math.round(x)),
    fmod: (x, y) => x % y, fdim: (x, y) => (x <= y ? 0 : x - y),
    fma: rt.fma, scalbn: rt.scalbn, ldexp: rt.scalbn, ilogb: rt.ilogb, copysign: rt.copysign,
  };
  for (const [k, fn] of Object.entries(libm)) {
    if (rt[k] === undefined) rt[k] = fn;
    if (rt[k + "f"] === undefined) rt[k + "f"] = (...a) => f(fn(...a));
  }
  rt.read_u64 = (p) => {
    const addr = rt.lin_addr(p);
    if (addr >= 0) return rt.DV.getBigUint64(addr, true);
    const v = p.buf[p.off];
    if (typeof v === "bigint") return v;
    const b = p.buf, o = p.off;
    const lo = ((b[o] & 0xff) | ((b[o + 1] & 0xff) << 8) | ((b[o + 2] & 0xff) << 16) | ((b[o + 3] & 0xff) << 24)) >>> 0;
    const hi = ((b[o + 4] & 0xff) | ((b[o + 5] & 0xff) << 8) | ((b[o + 6] & 0xff) << 16) | ((b[o + 7] & 0xff) << 24)) >>> 0;
    return (BigInt(hi) << 32n) | BigInt(lo);
  };
  rt.read_i64 = (p) => BigInt.asIntN(64, rt.read_u64(p));
})();
