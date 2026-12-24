// ---------------------------------------------------------------------------
// JS-native HashMap / HashSet kernel (`std::collections::{HashMap, HashSet}`)
// ---------------------------------------------------------------------------
//
// Two-tier JS `Map` backing replacing `hashbrown` in the `std` sysroot:
//   - Tier 1 (direct): `raw.m` maps JS primitive/string/BigInt keys directly
//     to Rust entry pointers (`*mut (K, V)` from `Box::into_raw`).
//   - Tier 2 (universal fallback): `raw.m` maps exact Rust `u64` hashes
//     (`BigInt`) to either a single entry pointer (common case, 0 extra
//     allocation) or an array of entry pointers on hash collision.
//
// Entry pointers are always either a JS `{ buf, off }` box slot or a non-zero
// integer address (linear heap address / ZST align) — never a JS `Array` — so
// `Array.isArray(bucket)` unambiguously distinguishes collision buckets from
// single-entry buckets.

(() => {
  const rt = globalThis.__rt;

  rt.hmap_new = () => ({ m: new Map(), n: 0 });
  rt.hmap_len = (h) => (h ? h.n : 0);
  rt.hmap_clear = (h) => {
    if (h) {
      h.m.clear();
      h.n = 0;
    }
  };

  // Tier 1 direct key ops.
  rt.hmap_dget = (h, k) => {
    if (!h) return 0;
    const p = h.m.get(k);
    return p === undefined ? 0 : p;
  };
  rt.hmap_dset = (h, k, ptr) => {
    const prev = h.m.get(k);
    h.m.set(k, ptr);
    if (prev === undefined) {
      h.n++;
      return 0;
    }
    return prev;
  };
  rt.hmap_ddel = (h, k) => {
    if (!h) return 0;
    const prev = h.m.get(k);
    if (prev === undefined) return 0;
    h.m.delete(k);
    h.n--;
    return prev;
  };

  // Token-wrapped key ops for `Entry` / `OccupiedEntry` / `VacantEntry` so
  // numeric keys like `-1` or `0x80000000` survive linear-memory `handleOf`.
  rt.hmap_wrap_key = (k) => ({ k });
  rt.hmap_dset_tok = (h, tok, ptr) => rt.hmap_dset(h, tok.k, ptr);
  rt.hmap_ddel_tok = (h, tok) => rt.hmap_ddel(h, tok.k);

  // Tier 2 hash-bucket ops (`hash` is a JS `BigInt` representing Rust `u64`).
  rt.hmap_blen = (h, hash) => {
    if (!h) return 0;
    const b = h.m.get(hash);
    return b === undefined ? 0 : Array.isArray(b) ? b.length : 1;
  };
  rt.hmap_bget = (h, hash, idx) => {
    const b = h.m.get(hash);
    return Array.isArray(b) ? b[idx] : b;
  };
  rt.hmap_bpush = (h, hash, ptr) => {
    const b = h.m.get(hash);
    h.n++;
    if (b === undefined) {
      h.m.set(hash, ptr);
      return 0;
    }
    if (Array.isArray(b)) {
      b.push(ptr);
      return b.length - 1;
    }
    h.m.set(hash, [b, ptr]);
    return 1;
  };
  rt.hmap_bdel = (h, hash, idx) => {
    if (!h) return 0;
    const b = h.m.get(hash);
    if (b === undefined) return 0;
    h.n--;
    if (!Array.isArray(b)) {
      h.m.delete(hash);
      return b;
    }
    const removed = b[idx];
    if (b.length === 2) {
      h.m.set(hash, b[1 - idx]);
    } else {
      b.splice(idx, 1);
    }
    return removed;
  };
  rt.hmap_bpush_tok = (h, tok, ptr) => rt.hmap_bpush(h, tok.k, ptr);
  rt.hmap_bdel_tok = (h, tok, idx) => rt.hmap_bdel(h, tok.k, idx);

  // Iteration / drain / retain / extract_if helpers (shared by Tier 1 & Tier 2).
  rt.hmap_entries = (h) => {
    const out = [];
    if (h) {
      for (const v of h.m.values()) {
        if (Array.isArray(v)) {
          for (let i = 0; i < v.length; i++) out.push(v[i]);
        } else {
          out.push(v);
        }
      }
    }
    return out;
  };
  rt.hmap_pairs = (h) => {
    const out = [];
    if (h) {
      for (const [k, v] of h.m.entries()) {
        if (Array.isArray(v)) {
          for (let i = 0; i < v.length; i++) out.push(k, v[i]);
        } else {
          out.push(k, v);
        }
      }
    }
    return out;
  };
  rt.hmap_del_kp = (h, k, ptr) => {
    if (!h) return;
    const b = h.m.get(k);
    if (b === undefined) return;
    if (!Array.isArray(b)) {
      if (b === ptr) {
        h.m.delete(k);
        h.n--;
      }
      return;
    }
    const idx = b.indexOf(ptr);
    if (idx < 0) return;
    h.n--;
    if (b.length === 2) {
      h.m.set(k, b[1 - idx]);
    } else {
      b.splice(idx, 1);
    }
  };
  rt.hmap_arr_len = (a) => (a ? a.length : 0);
  rt.hmap_arr_get = (a, i) => a[i];

  // Exact 128-bit BigInt key extraction for `&core::any::TypeId` (works for both
  // Object-model `{ data: [w0, w1, w2, w3] }` and 16-byte linear-memory `TypeId`).
  rt.hmap_typeid = (tid) => {
    if (typeof tid === "number") {
      rt.lin_init();
      const a = tid >>> 0;
      const lo = rt.DV.getBigUint64(a, true);
      const hi = rt.DV.getBigUint64(a + 8, true);
      return lo | (hi << 64n);
    }
    const obj = rt.tail_rec(tid);
    const d = obj.data;
    const w0 = BigInt(rt.addr(d[0], 0) >>> 0);
    const w1 = BigInt(rt.addr(d[1], 0) >>> 0);
    const w2 = BigInt(rt.addr(d[2], 0) >>> 0);
    const w3 = BigInt(rt.addr(d[3], 0) >>> 0);
    return w0 | (w1 << 32n) | (w2 << 64n) | (w3 << 96n);
  };
})();
