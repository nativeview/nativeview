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
// The bytes of the last few strings are kept, the one that was asked for last in front, so a
// repeated call returns the *same* record: `s.as_bytes().as_ptr() == s.as_bytes().as_ptr()`. A
// string that was cut out of these bytes (`bytes_str`) is kept with the place it came from, and
// that is where its bytes are: nothing is encoded again, and `part.as_ptr() as usize -
// whole.as_ptr() as usize` is the offset of the part, which is how a crate finds that out. An equal
// string may have been cut out somewhere else since, or too many others. Then the bytes are as good,
// but not at that place, which CONTRACT.md documents as not guaranteed.
//
// A string that was read out of memory (`as_str`), like that of an `Rc<str>`, is kept with where it was,
// too. Its bytes are a copy still, because those may change. But they have the address of the ones that
// were copied (`_origin`, see `addr`), which is what a pointer to them has.
globalThis.__rt.utf8 = (s) => globalThis.__rt._getEncoder().encode(s);
globalThis.__rt._strBytes = [];
globalThis.__rt._keep_bytes = (s, r, origin) => {
  const kept = globalThis.__rt._strBytes;
  if (kept.length === 16) kept.pop();
  kept.unshift({ s, r, origin });
  return r;
};
globalThis.__rt._encoded = (s, origin) => {
  const buf = globalThis.__rt.utf8(s);
  buf._strShared = true;
  buf._whole = s;
  buf._origin = origin;
  return { buf, off: 0, len: buf.length };
};
globalThis.__rt.str_bytes = (s) => {
  if (s !== null && typeof s === "object" && s.buf !== undefined) return s;
  const kept = globalThis.__rt._strBytes;
  for (let i = 0; i < kept.length; i++) {
    const found = kept[i];
    if (found.s !== s) continue;
    if (i > 0) {
      kept.copyWithin(1, 0, i);
      kept[0] = found;
    }
    return (found.r ??= globalThis.__rt._encoded(s, found.origin));
  }
  // Something may be left of it, although nobody asked for all of it in a while.
  const buf = kept.find(({ r }) => r?.buf._whole === s)?.r.buf;
  return globalThis.__rt._keep_bytes(s, buf === undefined ? globalThis.__rt._encoded(s) : { buf, off: 0, len: buf.length });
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
globalThis.__rt.bytes_str = (buf, off, len) => {
  const s = globalThis.__rt._decode(buf, off, len);
  if (buf?._strShared === true) {
    const last = globalThis.__rt._strBytes[0];
    if (last?.s !== s || last.r?.buf !== buf || last.r.off !== off) globalThis.__rt._keep_bytes(s, { buf, off, len });
  }
  return s;
};

globalThis.__rt._ASCII_CHUNK = 4096;
globalThis.__rt._decode = (buf, off, len) => {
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

// str_own(v): the `str` as bytes that can be written to, which is what a `&mut str` is. Nobody
// else has them, unlike what `str_bytes` hands out for every string that is equal. Neither is a
// heap block, and there is nothing to free (`_strShared` is there, either way).
globalThis.__rt.str_own = (v) => {
  const isString = typeof v === "string";
  if (!isString && v?.buf?._strShared !== true) return v;
  const buf = isString ? globalThis.__rt.utf8(v) : v.buf.slice(v.off, v.off + v.len);
  buf._strShared = false;
  return { buf, off: 0, len: buf.length };
};

globalThis.__rt.as_str = (v) => {
  const rt = globalThis.__rt;
  if (typeof v === "string") return v;
  if (v === null || typeof v !== "object" || v.buf === undefined) return "";
  const s = rt.bytes_str(v.buf, v.off, v.len);
  if (s === "" || v.buf._strShared === true) return s;
  const at = rt.lin_addr(v);
  const last = rt._strBytes[0];
  const isKept = last?.s === s && (at >= 0 ? last.origin === at : last.origin?.buf === v.buf && last.origin.off === v.off);
  if (!isKept) rt._keep_bytes(s, undefined, at >= 0 ? at : { buf: v.buf, off: v.off });
  return s;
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
