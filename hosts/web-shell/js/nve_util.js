// Helpers shared by nve_dom.js and nve_native_view.js: strict UTF-8, the `nve_abi::num` number
// format, Rust string semantics (`str::trim`, `to_ascii_lowercase`) and attribute syncing.

export const td = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }); // keep a leading U+FEFF
export const fail = (m) => { throw new Error("nve_dom: " + m); };
export const str = (v) => typeof v == "string";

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

// Rust `str::trim` (Unicode White_Space; linear scan, an end-anchored regex backtracks
// quadratically) and `to_ascii_lowercase`.
const WS = /[\t-\r \x85\xa0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]/;
export const trim = (s) => {
  let i = 0, j = s.length;
  while (i < j && WS.test(s[i])) i++;
  while (j > i && WS.test(s[j - 1])) j--;
  return s.slice(i, j);
};
export const lc = (s) => s.replace(/[A-Z]+/g, (c) => c.toLowerCase());

// Value of the first present key (`map.get(a).or_else(|| map.get(b))`).
export const first = (m, keys) => { for (const k of keys) if (m.has(k)) return m.get(k); };

// `null` removes; writes only on change.
export const setAttr = (el, k, v) => { if (v == null) el.removeAttribute(k); else if (el.getAttribute(k) !== v) el.setAttribute(k, v); };

// CSS `rgba()` with the alpha byte `a` printed like the mirror (`{:.3}` of `a / 255` as f32).
export const rgba = (r, g, b, a) => "rgba(" + r + "," + g + "," + b + "," + num(Math.fround(a / 255)) + ")";
