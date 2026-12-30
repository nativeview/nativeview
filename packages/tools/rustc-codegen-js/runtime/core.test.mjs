import assert from "node:assert/strict";
import { test } from "node:test";
import { loadRuntime } from "./testing.mjs";

const rt = loadRuntime();
const f64 = new Float64Array(1);
const u64 = new BigUint64Array(f64.buffer);
const bitsOf = (x) => { f64[0] = x; return u64[0]; };
const double = (bits) => { u64[0] = bits; return f64[0]; };
const MIN = Number.MIN_VALUE;
const MAX = Number.MAX_VALUE;

// The same numbers in every run.
function* numbers(count) {
  let state = 0x9e3779b97f4a7c15n;
  for (let i = 0; i < count; i++) {
    state ^= BigInt.asUintN(64, state << 13n);
    state ^= state >> 7n;
    state ^= BigInt.asUintN(64, state << 17n);
    yield state;
  }
}

test("the bits of a wide integer are the ones of its digits", () => {
  for (const bits of [64, 128]) {
    const all = (1n << BigInt(bits)) - 1n;
    const words = [...numbers(64)].map((v, i, a) => ((a[(i * 7 + 1) % 64] << 64n) | v) & all);
    const shifted = words.map((v, i) => v >> BigInt((i * 2) % bits));
    for (const v of [0n, 1n, all, all >> 1n, 1n << BigInt(bits - 1), 1n << 32n, 0xffffffffn, ...words, ...shifted]) {
      const digits = v.toString(2).padStart(bits, "0");
      const reversed = [...digits].reverse().join("");
      assert.equal(rt.ctlz(v, bits), (digits + "1").indexOf("1"), `ctlz ${v}`);
      assert.equal(rt.cttz(v, bits), (reversed + "1").indexOf("1"), `cttz ${v}`);
      assert.equal(rt.ctpop(v, bits), digits.replaceAll("0", "").length, `ctpop ${v}`);
      assert.equal(rt.bitreverse(v, bits), BigInt("0b" + reversed), `bitreverse ${v}`);
      assert.equal(rt.bswap(v, bits), BigInt("0b" + digits.match(/.{8}/g).reverse().join("")), `bswap ${v}`);
    }
  }
});

test("a signed integer has the bits of its two's complement", () => {
  assert.deepEqual([rt.ctlz(-1n, 64), rt.cttz(-2n, 64), rt.ctpop(-1n, 128)], [0, 1, 128]);
  assert.equal(rt.bswap(-2n, 64), 0xfeffffffffffffffn);
});

test("a wide integer becomes the closest f32 and not the one closest to its double", () => {
  const unit = 1n << 40n;
  const half = (1n << 63n) + unit / 2n;
  for (const [v, expected] of [
    [0n, 0], [5n, 5], [-5n, -5], [16777217n, 16777216], [16777219n, 16777220],
    [half, 2 ** 63], [half + 1n, 2 ** 63 + 2 ** 40], [half - 1n, 2 ** 63], [half + unit, 2 ** 63 + 2 ** 41],
    [-(half + 1n), -(2 ** 63 + 2 ** 40)],
    [(1n << 64n) - 1n, 2 ** 64], [(1n << 128n) - 1n, Infinity], [((1n << 24n) - 1n) << 104n, 3.4028234663852886e38],
  ]) assert.equal(rt.big_f32(v), expected, String(v));
});

test("a power is what C says it is", () => {
  const cases = [[1, NaN, 1], [1, Infinity, 1], [-1, Infinity, 1], [-1, -Infinity, 1], [NaN, 0, 1], [NaN, 1, NaN], [2, 10, 1024], [-8, 1 / 3, NaN], [0, -1, Infinity], [0.5, Infinity, 0]];
  for (const [x, y, expected] of cases) assert.equal(rt.pow(x, y), expected, `${x} ** ${y}`);
  assert.equal(rt.powf(3, 0.5), Math.fround(Math.sqrt(3)));
});

test("a half is rounded away from zero", () => {
  const cases = [[0.5, 1], [-0.5, -1], [1.5, 2], [-1.5, -2], [2.5, 3], [-2.5, -3], [0.49999999999999994, 0], [-0.2, -0], [-0, -0], [4503599627370497, 4503599627370497], [Infinity, Infinity], [NaN, NaN]];
  for (const [x, expected] of cases) assert.ok(Object.is(rt.round(x), expected), `${x} -> ${rt.round(x)}`);
});

test("a scaled number is rounded once", () => {
  for (let n = -1074; n <= 1023; n++) assert.equal(rt.scalbn(1, n), n < -1022 ? double(1n << BigInt(n + 1074)) : double(BigInt(n + 1023) << 52n));
  for (const [x, n, expected] of [
    [1, -1075, 0], [1.5, -1075, MIN], [-1.5, -1075, -MIN], [MIN, 1074, 1], [MIN, 2097, 2 ** 1023], [MIN, 2098, Infinity], [MAX, -2098, MIN], [MAX, -2099, 0],
    // Exactly between two subnormals, and a little more than that.
    [double(0x3ff4000000000000n), -1073, 2 * MIN], [double(0x3ff4000000000001n), -1073, 3 * MIN], [double(0x3ffc000000000000n), -1073, 4 * MIN],
    [1.5, 0x7fffffff, Infinity], [1.5, -0x80000000, 0], [0, 5000, 0], [Infinity, -5000, Infinity], [NaN, 3, NaN],
  ]) assert.equal(rt.scalbn(x, n), expected, `${x} * 2^${n}`);
  assert.ok(Object.is(rt.scalbn(-0, 9), -0));
  assert.equal(rt.scalbnf(1.5, -150), Math.fround(2 ** -149));
  assert.equal(rt.ldexp(3, 4), 48);
});

test("the exponent of a number is that of its first bit", () => {
  const cases = [[1, 0], [-1, 0], [1.999, 0], [2, 1], [0.5, -1], [0.3, -2], [MIN, -1074], [3 * MIN, -1073], [2 ** -1022, -1022], [MAX, 1023], [Infinity, 0x7fffffff], [-Infinity, 0x7fffffff]];
  for (const [x, expected] of cases) assert.deepEqual([rt.ilogb(x), rt.ilogbf(x)], [expected, expected], String(x));
});

test("a fused product and sum is rounded once", () => {
  const exact = (x) => {
    const bits = bitsOf(Math.abs(x)), exponent = Number(bits >> 52n);
    const size = (bits & 0xfffffffffffffn) | (exponent === 0 ? 0n : 1n << 52n);
    return (x < 0 ? -size : size) << BigInt(Math.max(exponent, 1) - 1);
  };
  const isClosest = (x, y, z, result) => {
    // In units of 2^-2148, where every double, every product and every sum is an integer.
    const wide = (v) => exact(v) << 1074n;
    const value = exact(x) * exact(y) + wide(z);
    if (!Number.isFinite(result)) return (value < 0n ? -value : value) >= wide(MAX) + (wide(MAX) - wide(double(bitsOf(MAX) - 1n))) / 2n;
    if (value !== 0n && result !== 0 && value < 0n !== result < 0) return false;
    const size = value < 0n ? -value : value, near = wide(Math.abs(result)), bits = bitsOf(Math.abs(result));
    if (size === near) return true;
    const isAbove = size > near;
    // Past the largest one, the next would be as far away as the one before.
    const next = bits === bitsOf(MAX) && isAbove ? 2n * near - wide(double(bits - 1n)) : wide(double(isAbove ? bits + 1n : bits - 1n));
    const [off, gap] = isAbove ? [size - near, next - near] : [near - size, near - next];
    return 2n * off < gap || (2n * off === gap && (bits & 1n) === 0n);
  };
  const all = [...numbers(6000)];
  let tested = 0;
  for (let i = 0; i + 2 < all.length; i += 3) {
    // Exponents that let the product and the addend meet, anywhere in the range.
    const [ex, spread] = [Number(all[i] >> 53n) % 2047, Number(all[i + 1] >> 40n) % 130 - 65];
    const ey = Number(all[i + 1] >> 53n) % 2047;
    const ez = Math.min(2046, Math.max(0, ex + ey - 1023 + spread));
    const make = (v, e) => double((v & 0x800fffffffffffffn) | (BigInt(e) << 52n));
    const [x, y, z] = [make(all[i], ex), make(all[i + 1], ey), make(all[i + 2], ez)];
    for (const [a, b, c] of [[x, y, z], [x, y, -(x * y)]]) {
      if (!Number.isFinite(c)) continue;
      assert.ok(isClosest(a, b, c, rt.fma(a, b, c)), `${a} * ${b} + ${c} = ${rt.fma(a, b, c)}`);
      tested++;
    }
  }
  assert.ok(tested > 2500, String(tested));
});

test("a fused product and sum is exact about zeros, infinities and what cancels", () => {
  const up = 1 + 2 ** -52;
  const cases = [
    [up, up, -(1 + 2 ** -51), 2 ** -104], [0.1, 10, -1, 5.551115123125783e-17],
    [MAX, 2, -MAX, MAX], [MAX, MAX, -Infinity, -Infinity], [MAX, MAX, NaN, NaN], [MIN, MIN, 0, 0], [MIN, -MIN, 0, -0], [MIN, MIN, MIN, MIN], [MIN, 0.5, MIN, 2 * MIN], [MIN, 0.5, 0, 0], [MIN, 0.75, 0, MIN],
    [0, 5, -0, 0], [0, -5, -0, -0], [0, 5, 3, 3], [Infinity, 0, 1, NaN], [Infinity, 1, -Infinity, NaN], [Infinity, -1, 5, -Infinity], [2, 3, -6, 0], [1, 1, 2 ** -60, 1], [1, 1, -(2 ** -54), 1], [1, 1, -(2 ** -53), 1 - 2 ** -53],
  ];
  for (const [x, y, z, expected] of cases) {
    const result = rt.fma(x, y, z);
    assert.ok(Object.is(result, expected), `${x} * ${y} + ${z}: ${result}, not ${expected}`);
  }
});

test("a fused product and sum of f32 is not rounded to a double first", () => {
  const f = Math.fround;
  const next = f(1 + 2 ** -23);
  // Just above the middle between two f32, where the double in between is the middle.
  assert.equal(rt.fmaf(next, next, f(2 ** -24)), f(1 + 2 ** -22 + 2 ** -23));
  assert.equal(rt.fmaf(1, 1, f(2 ** -24)), 1);
  assert.equal(rt.fmaf(next, 1, f(2 ** -24)), f(1 + 2 ** -22));
  assert.equal(rt.fmaf(f(1 + 2 ** -12), f(1 + 2 ** -12), f(2 ** -80)), f(1 + 2 ** -11 + 2 ** -23));
  assert.equal(rt.fmaf(f(1 + 2 ** -12), f(1 + 2 ** -12), f(-(2 ** -80))), f(1 + 2 ** -11));
  assert.equal(rt.fmaf(f(3e38), 2, f(-3e38)), f(3e38));
  assert.ok(Number.isNaN(rt.fmaf(Infinity, 0, 1)));
});

test("a positive difference is one or nothing", () => {
  assert.deepEqual([rt.fdim(5, 3), rt.fdim(3, 5), rt.fdim(Infinity, Infinity), rt.fdim(1, -Infinity)], [2, 0, 0, Infinity]);
  assert.ok(Number.isNaN(rt.fdim(NaN, 1)) && Number.isNaN(rt.fdim(1, NaN)));
});

test("a string that was cut out of another one has its bytes in there", () => {
  const rt = loadRuntime();
  const whole = rt.str_bytes("one tw\u00f6 two");
  const at = (s) => rt.addr(rt.slice_ptr(s), 1) - rt.addr(rt.slice_ptr("one tw\u00f6 two"), 1);
  const cut = (from, to) => rt.bytes_str(whole.buf, from, to - from);
  for (const [from, to] of [[0, 3], [4, 8], [9, 12], [4, 6], [12, 12], [0, 12]]) {
    const part = cut(from, to);
    const bytes = rt.str_bytes(part);
    assert.deepEqual([bytes.buf === whole.buf, bytes.off, bytes.len, at(part)], [true, from, to - from, from]);
    assert.equal(rt.bytes_str(bytes.buf, bytes.off, bytes.len), part);
  }
  // And one that was cut out of that. An equal one is where the last of them was.
  const part = rt.str_bytes(cut(4, 12));
  assert.equal(at(rt.bytes_str(part.buf, part.off + 5, 2)), 9);
  assert.deepEqual([at(cut(4, 6)), at(cut(9, 11)), at("tw")], [4, 9, 9]);
  // Whoever else asks gets bytes of its own, and enough of them end it.
  for (let i = 0; i < 16; i++) rt.str_bytes("other " + i);
  assert.equal(rt.str_bytes("one tw\u00f6 two").buf === whole.buf, false);
  assert.equal(rt._strBytes.length, 16);
  // As long as there is a part of it, there is all of it.
  const text = "abcdefghijklmnopqrstuvwxyz0123456789";
  const { buf } = rt.str_bytes(text);
  for (let i = 0; i < 36; i++) rt.bytes_str(buf, i, 1);
  assert.deepEqual([rt.str_bytes(text).buf === buf, rt.str_bytes(text).off, rt.str_bytes(text).len], [true, 0, 36]);
  // One that is asked for in between stays.
  const kept = rt.str_bytes("kept");
  for (let i = 0; i < 100; i++) {
    rt.str_bytes("more " + i);
    assert.equal(rt.str_bytes("kept"), kept);
  }
  // Bytes that somebody writes to are nobody's.
  const own = rt.str_own("kept");
  assert.equal(rt.str_bytes(rt.bytes_str(own.buf, 0, 4)), kept);
  assert.notEqual(rt.str_bytes(rt.bytes_str(own.buf, 0, 2)).buf, own.buf);
});

test("the bytes of a string that was read out of memory have the address of those", () => {
  const rt = loadRuntime();
  const memory = [..."one two"].map((c) => c.charCodeAt(0));
  const block = { buf: [{ strong: 1 }, ...memory], off: 1 };
  const read = (off, len) => rt.as_str({ buf: block.buf, off, len });
  const whole = read(1, 7);
  assert.equal(whole, "one two");
  const start = rt.addr(block, 1);
  const bytes = rt.str_bytes(whole);
  assert.equal(rt.addr(bytes, 1), start);
  assert.ok(rt.ptr_eq({ buf: bytes.buf, off: 4 }, { buf: block.buf, off: 5 }));
  assert.ok(!rt.ptr_eq({ buf: bytes.buf, off: 4 }, block));
  assert.equal(rt.offset_from({ buf: bytes.buf, off: 4 }, block), 4);
  assert.equal(rt.ptr_cmp({ buf: bytes.buf, off: 4 }, block, 1), 1);
  // A part is where it was cut out, by its bytes and by the memory.
  const part = rt.bytes_str(bytes.buf, 4, 3);
  assert.equal(rt.addr(rt.str_bytes(part), 1) - start, 4);
  assert.equal(rt.addr(rt.str_bytes(read(5, 3)), 1) - start, 4);
  // They are a copy: neither a write to the memory nor one more string changes them.
  block.buf[1] = 0x4f;
  assert.equal(rt.bytes_str(rt.str_bytes("one two").buf, 0, 3), "one");
  assert.equal(read(1, 7), "One two");
  assert.equal(rt.addr(rt.str_bytes("One two"), 1), start);
  // An equal string somewhere else is one of its own.
  const other = { buf: [..."one two"].map((c) => c.charCodeAt(0)), off: 0, len: 7 };
  assert.equal(rt.addr(rt.str_bytes(rt.as_str(other)), 1), rt.addr(other, 1));
  assert.notEqual(rt.addr(other, 1), start);
  // Asked for again and again, there is one copy.
  assert.equal(rt.str_bytes(rt.as_str(other)).buf, rt.str_bytes(rt.as_str(other)).buf);
  // In linear memory the address is a number already.
  const at = rt.lin_alloc(3, 1);
  rt.U8.set([97, 98, 99], at);
  const linear = rt.as_str({ buf: rt.U8, off: at, len: 3 });
  assert.equal(rt.addr(rt.str_bytes(linear), 1), at);
  assert.equal(rt.as_str({ buf: [], off: 0, len: 0 }), "");
  assert.equal(rt.as_str("text"), "text");
  assert.equal(rt.as_str(null), "");
});
