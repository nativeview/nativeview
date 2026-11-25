// nve_dom_abi.generated.js vs Rust ground truth (facts from dom_parity.rs) + the num spec.
import { test } from "node:test";
import assert from "node:assert/strict";
import * as A from "../nve_dom_abi.generated.js";
import { num } from "../nve_dom.js";
import { fixtures, hex, toHex } from "./harness.mjs";

const { facts } = fixtures;
const snake = (name) => name.replace(/([a-z0-9])([A-Z])/g, "$1_$2").toUpperCase();

test("consts match nve-abi / nve-components / nve-backend-web", () => {
  for (const [k, v] of Object.entries(facts.consts)) assert.equal(A[k], v, k);
});

test("enum discriminants and keyword tables match the Rust enums and CSS translation", () => {
  for (const [prefix, rows] of Object.entries(facts.enums)) {
    for (const [suffix, value, a, b] of rows) {
      assert.equal(A[`${prefix}_${suffix}`], value, `${prefix}_${suffix}`);
      if (prefix.startsWith("NVE_FLEX_")) assert.equal(A[`${prefix}_CSS`][value], a, `${prefix}_CSS[${value}]`);
      if (prefix == "NVE_COMP") assert.equal(A.NVE_COMP_HTML[value], a, `NVE_COMP_HTML[${value}]`);
      if (prefix == "NVE_DIM") assert.equal(A.NVE_DIM_UNIT[value], a);
      if (prefix == "NVE_RESIZE") assert.equal(A.NVE_RESIZE_NAME[value], a), assert.equal(A.NVE_RESIZE_CSS[value], b);
    }
    for (const [suffix, value, name] of rows) if (typeof name == "string" && A[`${prefix}_NAME`]) assert.equal(A[`${prefix}_NAME`][value], name, `${prefix}_NAME ${suffix}`);
    for (const t of ["CSS", "UNIT", "NAME", "PX", "ALPHA"]) if (Array.isArray(A[`${prefix}_${t}`])) assert.equal(A[`${prefix}_${t}`].length, rows.length, `${prefix}_${t} length`);
  }
  assert.equal(Object.keys(A.NVE_COMP_HTML).length, facts.enums.NVE_COMP.length);
});

const read = (dv, u8, type, o) => {
  if (type.startsWith("bytes:")) return toHex(u8.subarray(o, o + +type.slice(6)));
  return {
    u8: () => u8[o], u16: () => dv.getUint16(o, true), u32: () => dv.getUint32(o, true), i32: () => dv.getInt32(o, true),
    u64: () => "" + dv.getBigUint64(o, true), i64: () => "" + dv.getBigInt64(o, true), f32: () => dv.getFloat32(o, true), f64: () => dv.getFloat64(o, true),
  }[type]();
};
const size = (type) => (type.startsWith("bytes:") ? +type.slice(6) : A.NVE_RECORDS[type]?.[0] ?? { u8: 1, u16: 2, u32: 4, i32: 4, f32: 4, u64: 8, i64: 8, f64: 8 }[type]);

// Flattens a record into { "a.b": value } by walking NVE_RECORDS; checks the flat offset consts too.
function flatten(record, dv, u8, base, prefix, out) {
  const [recSize, fields] = A.NVE_RECORDS[record];
  assert.equal(A[`${snake(record)}_SIZE`], recSize, `${record} size const`);
  let end = 0;
  for (const [field, offset, type] of fields) {
    assert.equal(A[`${snake(record)}_${field.toUpperCase()}`], offset, `${record}.${field} offset const`);
    assert.equal(offset, end, `${record}.${field} contiguous`);
    end = offset + size(type);
    if (A.NVE_RECORDS[type]) flatten(type, dv, u8, base + offset, prefix + field + ".", out);
    else out[prefix + field] = read(dv, u8, type, base + offset);
  }
  assert.equal(end, recSize, `${record} covers its size`);
  return out;
}

test("every wire record decodes Rust-encoded bytes at the generated offsets", () => {
  const seen = new Set();
  for (const { record, hex: h, values } of facts.records) {
    const u8 = hex(h), dv = new DataView(u8.buffer);
    assert.equal(u8.length, A.NVE_RECORDS[record][0], `${record}: fact bytes are exactly one record`);
    const got = flatten(record, dv, u8, 0, "", {});
    assert.deepEqual(Object.keys(got).sort(), Object.keys(values).sort(), `${record} field set`);
    for (const [k, v] of Object.entries(values)) assert.equal(got[k], v, `${record}.${k}`);
    seen.add(record);
  }
  // Shared value records are covered through the records that embed them.
  const nested = new Set(Object.values(A.NVE_RECORDS).flatMap(([, f]) => f.map((x) => x[2])).filter((t) => A.NVE_RECORDS[t]));
  for (const r of Object.keys(A.NVE_RECORDS)) assert.ok(seen.has(r) || nested.has(r), `record ${r} has no Rust fact`);
});

test("num() follows nve_abi::num::write_f64", () => {
  const cases = [
    [0, "0"], [-0, "0"], [12, "12"], [0.5, "0.5"], [-3.125, "-3.125"], [1 / 3, "0.333"], [2 / 3, "0.667"],
    [0.1, "0.1"], [0.0005, "0.001"], [0.0004, "0"], [-0.0004, "0"], [-0.0005, "-0.001"], [Math.fround(0.0025), "0.002"],
    [100.0499, "100.05"], [1e-300, "0"], [NaN, "0"], [Infinity, "0"], [-Infinity, "0"], [123456789.0123, "123456789.012"],
    [1e13 + 0.25, "10000000000000.25"], [1e300, "18446744073709551.615"],
    [-1e300, "-18446744073709551.615"], [Math.fround(1e20), "18446744073709551.615"], [Math.fround(-2147483648), "-2147483648"],
  ];
  for (const [v, s] of cases) assert.equal(num(v), s, `num(${v})`);
});
