// The `str` hybrid. A `&str` is a JavaScript string, and its byte view is
// produced on demand by the three helpers below: the encoder and the decoder
// are built lazily on first use, avoiding eager native ICU setup at startup.
(() => {
  let enc, dec;
  globalThis.__rt._getEncoder = () => enc || (enc = new TextEncoder());
  globalThis.__rt._getDecoder = () => dec || (dec = new TextDecoder());
})();

// str_bytes(s): the UTF-8 bytes of a JavaScript string as `{ buf, off, len }`,
// which is `str::as_bytes` and `str::as_ptr`.
//
// `buf` is a `Uint8Array` directly from `TextEncoder.encode`, avoiding a
// per-byte JS Array copy under `--jitless`. Every runtime helper (`copy`,
// `overwrite`, `bytes_str`, `unwindow`, `to_linear`, etc.) accepts both plain
// Arrays and `Uint8Array` byte buffers uniformly.
//
// A four entry memo ring keyed by the string returns the *same* record for a
// repeated call, so `s.as_bytes().as_ptr() == s.as_bytes().as_ptr()` holds in
// the shapes a program actually writes and a byte slice compared with itself
// takes the fast path. Correctness never depends on it: the ring is four
// entries, so a fifth distinct string evicts the first, and two records over
// equal bytes are as good as one everywhere but pointer identity — which
// CONTRACT.md documents as not guaranteed across independent calls.
globalThis.__rt.utf8 = (s) => globalThis.__rt._getEncoder().encode(s);
globalThis.__rt._strBytes = [];
globalThis.__rt._strBytesNext = 0;
globalThis.__rt.str_bytes = (s) => {
  if (s !== null && typeof s === "object" && s.buf !== undefined) return s;
  const memo = globalThis.__rt._strBytes;
  for (let i = 0; i < memo.length; i++) {
    if (memo[i].s === s) return memo[i].r;
  }
  const bytes = globalThis.__rt.utf8(s);
  bytes._strMemo = true;
  const record = { buf: bytes, off: 0, len: bytes.length };
  memo[globalThis.__rt._strBytesNext] = { s: s, r: record };
  globalThis.__rt._strBytesNext = (globalThis.__rt._strBytesNext + 1) % 4;
  return record;
};

// str_len(s): the UTF-8 byte length of a JavaScript string, which is the
// metadata of a `&str`.
//
// The fast path is the common one: a string whose every code unit is below 0x80
// is one byte per unit, so its length is the answer and nothing is encoded. A
// scan is still O(n), but it allocates nothing, and it is exact for the
// surrogate pairs an astral character arrives as.
globalThis.__rt.str_len = (s) => {
  if (s !== null && typeof s === "object" && typeof s.len === "number") return s.len;
  for (let i = 0; i < s.length; i++) {
    if (s.charCodeAt(i) > 0x7f) return globalThis.__rt._getEncoder().encode(s).length;
  }
  return s.length;
};

// bytes_str(buf, off, len): decodes the `len` UTF-8 bytes at `buf[off]` back
// into a JavaScript string, which is `str::from_utf8_unchecked` and a raw
// pointer whose pointee is `str`.
//
// The bytes are a plain array (see str_bytes), which the decoder does not take,
// so they are copied into a `Uint8Array` first; a typed array that arrived from
// somewhere else is sliced directly.
//
// The ASCII fast path is what a `String` built out of `alloc` actually hits:
// every byte below 0x80 is its own code point, so the string is assembled
// directly and neither the copy nor the decoder runs. `String.fromCharCode`
// takes a bounded run of arguments, so the loop chunks; above the chunk size,
// or at the first byte that is not ASCII, the decoder takes over.
globalThis.__rt._ASCII_CHUNK = 4096;
globalThis.__rt.bytes_str = (buf, off, len) => {
  // A zero length `str` reads nothing, and the buffer it names may not exist at
  // all: `let none: [u8; 0] = []` is a zero sized place, whose JavaScript value
  // is `undefined`.
  if (len === 0) return "";
  if (typeof buf === "number") {
    off = (buf + (off | 0)) >>> 0;
    buf = globalThis.__rt.U8;
  }
  if (len <= globalThis.__rt._ASCII_CHUNK) {
    let ascii = true;
    for (let i = 0; i < len; i++) {
      if (buf[off + i] > 0x7f) {
        ascii = false;
        break;
      }
    }
    if (ascii) {
      return String.fromCharCode.apply(
        null,
        buf instanceof Uint8Array
          ? buf.subarray(off, off + len)
          : Array.prototype.slice.call(buf, off, off + len),
      );
    }
  }
  const bytes = buf instanceof Uint8Array
    ? buf.subarray(off, off + len)
    : Uint8Array.from(Array.prototype.slice.call(buf, off, off + len));
  return globalThis.__rt._getDecoder().decode(bytes);
};

globalThis.__rt.as_str = (v) => {
  if (typeof v === "string") return v;
  if (v !== null && typeof v === "object" && v.buf !== undefined) {
    return globalThis.__rt.bytes_str(v.buf, v.off, v.len);
  }
  return "";
};

// ---------------------------------------------------------------------------
// JS-native dual-state String helpers (`rcgjs.str.*` markers)
// ---------------------------------------------------------------------------

globalThis.__rt.str_as_str = (s) => (typeof s === "string" ? s : "");

globalThis.__rt.str_from_str = (s) => globalThis.__rt.as_str(s);

globalThis.__rt.str_push_str = (a, b) =>
  (typeof a === "string" ? a : "") + globalThis.__rt.as_str(b);

globalThis.__rt.str_push_char = (a, ch) =>
  (typeof a === "string" ? a : "") + String.fromCodePoint(ch >>> 0);

globalThis.__rt.str_into_raw = (s, capHint) => {
  const str = typeof s === "string" ? s : "";
  const capReq = capHint >>> 0;
  if (str.length === 0) {
    if (capReq === 0) return [globalThis.__rt._dangling(1), 0, 0];
    return [{ buf: new Array(capReq), off: 0 }, 0, capReq];
  }
  let ascii = true;
  for (let i = 0; i < str.length; i++) {
    if (str.charCodeAt(i) > 0x7f) {
      ascii = false;
      break;
    }
  }
  if (ascii) {
    const len = str.length;
    const cap = len > capReq ? len : capReq;
    const arr = new Array(cap);
    for (let i = 0; i < len; i++) arr[i] = str.charCodeAt(i);
    return [{ buf: arr, off: 0 }, len, cap];
  }
  const encoded = globalThis.__rt._getEncoder().encode(str);
  const len = encoded.length;
  const cap = len > capReq ? len : capReq;
  const arr = new Array(cap);
  for (let i = 0; i < len; i++) arr[i] = encoded[i];
  return [{ buf: arr, off: 0 }, len, cap];
};
