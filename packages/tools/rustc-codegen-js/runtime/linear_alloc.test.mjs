// The heap in linear memory: `lin_alloc`, `lin_realloc` and `lin_dealloc`.
import assert from "node:assert/strict";
import test from "node:test";

import { loadRuntime } from "./testing.mjs";

// The same numbers in every run.
const random = (seed) => (below) => {
  seed = (Math.imul(seed, 1103515245) + 12345) >>> 0;
  return (seed >>> 8) % below;
};

test("alignment, coalescing, reuse, and double-free guard", () => {
  const rt = loadRuntime();
  const a = rt.lin_alloc(24, 16);
  const b = rt.lin_alloc(32, 32);
  const c = rt.lin_alloc(16, 8);
  assert.equal(a % 16, 0);
  assert.equal(b % 32, 0);
  assert.equal(c % 8, 0);
  assert.ok(b >= a + 24);
  assert.ok(c >= b + 32);

  rt.lin_dealloc(b, 32, 32);
  rt.lin_dealloc(a, 24, 16);
  // Coalesced [a .. c) should satisfy a 48-byte aligned request before c.
  const d = rt.lin_alloc(48, 16);
  assert.equal(d, a);

  assert.throws(() => rt.lin_dealloc(b, 32, 32), /does not name a live allocation/);
  rt.lin_dealloc(d, 48, 16);
  rt.lin_dealloc(c, 16, 8);
});

test("realloc grows in place, shrinks, and relocates while preserving bytes", () => {
  const rt = loadRuntime();
  const p = rt.lin_alloc_zeroed(16, 8);
  for (let i = 0; i < 16; i++) rt.U8[p + i] = i + 1;

  // At frontier -> grows in place.
  const p2 = rt.lin_realloc(p, 16, 8, 64);
  assert.equal(p2, p);
  for (let i = 0; i < 16; i++) assert.equal(rt.U8[p2 + i], i + 1);

  // Pin frontier with another block so next growth relocates.
  const pin = rt.lin_alloc(16, 8);
  const p3 = rt.lin_realloc(p2, 64, 8, 256);
  assert.notEqual(p3, p2);
  for (let i = 0; i < 16; i++) assert.equal(rt.U8[p3 + i], i + 1);

  // Shrink in place.
  const p4 = rt.lin_realloc(p3, 256, 8, 32);
  assert.equal(p4, p3);
  for (let i = 0; i < 16; i++) assert.equal(rt.U8[p4 + i], i + 1);

  rt.lin_dealloc(p4, 32, 8);
  rt.lin_dealloc(pin, 16, 8);
});

test("blocks of any size and alignment never share a byte and are all given back", () => {
  for (const seed of [1, 2, 3]) {
    const rt = loadRuntime();
    const rnd = random(seed);
    const first = rt.lin_alloc(1, 1);
    rt.lin_dealloc(first, 1, 1);
    const blocks = [];
    let most = 0, used = 0, top = 0;
    const check = ({ at, size, align, mark }) => {
      assert.equal(at % align, 0);
      assert.ok(rt.lin_is_live(at));
      assert.ok(rt.U8.subarray(at, at + size).every((byte) => byte === mark), `a block at ${at} changed`);
    };
    const newSize = () => [1, 3, 8, 24, 24, 40, 100, 1000][rnd(8)] + rnd(9);
    for (let step = 0; step < 6000; step++) {
      const i = rnd(blocks.length + 1), block = blocks[i];
      const action = rnd(5);
      if (block === undefined || (action < 2 && blocks.length < 300)) {
        const size = newSize(), align = 1 << rnd(6), mark = 1 + rnd(255);
        const at = rt.lin_alloc(size, align);
        rt.U8.fill(mark, at, at + size);
        blocks.push({ at, size, align, mark });
        used += size;
      } else if (action === 2) {
        const size = newSize();
        const at = rt.lin_realloc(block.at, block.size, block.align, size);
        if (at !== block.at) assert.ok(!rt.lin_is_live(block.at));
        check({ ...block, at, size: Math.min(size, block.size) });
        rt.U8.fill(block.mark, at, at + size);
        used += size - block.size;
        Object.assign(block, { at, size });
      } else {
        check(block);
        rt.lin_dealloc(block.at, block.size, block.align);
        assert.ok(!rt.lin_is_live(block.at));
        blocks[i] = blocks[blocks.length - 1];
        blocks.pop();
        used -= block.size;
      }
      most = Math.max(most, used);
      top = blocks.reduce((end, { at, size }) => Math.max(end, at + size), top);
    }
    blocks.forEach(check);
    const sorted = blocks.toSorted((a, b) => a.at - b.at);
    sorted.forEach(({ at, size }, i) => assert.ok(i + 1 === sorted.length || at + size <= sorted[i + 1].at));
    assert.ok(top - first < 2 * most, `${top - first} bytes for at most ${most}`);
    // What is left is one block again, and it starts where the heap did.
    for (const { at, size, align } of blocks) rt.lin_dealloc(at, size, align);
    assert.equal(rt.lin_alloc(top - first + 1, 1), first);
  }
});

test("a free block with room is used before the heap grows, wherever it is", () => {
  const rt = loadRuntime();
  const all = Array.from({ length: 200 }, () => rt.lin_alloc(100, 4));
  for (let i = 0; i < 200; i += 2) rt.lin_dealloc(all[i], 100, 4);
  const end = all[199] + 100;
  // The last ones to be freed are asked first, and twice as much room as needed is always found.
  assert.equal(rt.lin_alloc(100, 4), all[198]);
  for (let i = 0; i < 99; i++) assert.ok(rt.lin_alloc(50, 4) < end);
  // Between two blocks that are freed is not a border any more.
  rt.lin_dealloc(all[1], 100, 4);
  rt.lin_dealloc(all[5], 100, 4);
  rt.lin_dealloc(all[3], 100, 4);
  assert.throws(() => rt.lin_dealloc(all[3], 100, 4), /does not name a live allocation/);
});

test("memory that is nearly full is searched for the one block that fits", () => {
  const rt = loadRuntime();
  const first = rt.lin_alloc(1000, 8);
  const pins = [];
  // One block with exactly enough room, under many of its class that are too small.
  const holes = [first, ...Array.from({ length: 50 }, () => { pins.push(rt.lin_alloc(8, 8)); return rt.lin_alloc(600, 8); })];
  pins.push(rt.lin_alloc(8, 8));
  for (const at of holes) rt.lin_dealloc(at, 0, 8);
  const rest = rt.U8.length - (pins.at(-1) + 8);
  const last = rt.lin_alloc(rest, 1);
  assert.equal(rt.lin_alloc(1000, 8), first);
  assert.throws(() => rt.lin_alloc(1000, 8), /linear memory exhausted/);
  assert.throws(() => rt.lin_alloc(0xffff_ffff, 1), /linear memory exhausted/);
  rt.lin_dealloc(last, rest, 1);
  assert.equal(rt.lin_alloc(1000, 8), last);
});

test("a block grows into the free one behind it and gives back what it does not need", () => {
  const rt = loadRuntime();
  const [a, b, c] = [64, 64, 8].map((size) => rt.lin_alloc(size, 8));
  rt.lin_dealloc(b, 64, 8);
  assert.equal(rt.lin_realloc(a, 64, 8, 100), a);
  assert.equal(rt.lin_alloc(28, 1), a + 100);
  assert.notEqual(rt.lin_realloc(a, 100, 8, 101), a);
  const d = rt.lin_alloc(100, 8);
  assert.equal(d, a);
  assert.equal(rt.lin_realloc(d, 100, 8, 40), d);
  assert.equal(rt.lin_alloc(60, 1), d + 40);
  rt.lin_dealloc(c, 8, 8);
});

test("the time to find a block does not depend on how many are free", () => {
  const cost = (count) => {
    const rt = loadRuntime();
    const rnd = random(7);
    const size = () => 8 * (1 + rnd(40));
    const blocks = Array.from({ length: count }, () => { const n = size(); return [rt.lin_alloc(n, 8), n]; });
    for (let i = 0; i < count; i += 2) { rt.lin_dealloc(...blocks[i], 8); blocks[i] = undefined; }
    const from = process.cpuUsage().user;
    for (let step = 0; step < 60_000; step++) {
      const i = rnd(count);
      if (blocks[i]) { rt.lin_dealloc(...blocks[i], 8); blocks[i] = undefined; }
      else { const n = size(); blocks[i] = [rt.lin_alloc(n, 8), n]; }
    }
    return process.cpuUsage().user - from;
  };
  cost(100);
  const [few, many] = [cost(200), cost(20_000)];
  assert.ok(many < 8 * few + 20_000, `${few} µs with few blocks and ${many} µs with many`);
});

test("an address that is used again keeps no object of what was there", () => {
  const rt = loadRuntime();
  const old = { s: "old" };
  const bytesAt = (addr) => {
    const block = rt.alloc(8, 1);
    block.buf.fill(7);
    rt.to_linear(block, 1);
    return rt.lin_addr({ buf: block.buf, off: addr });
  };

  // Freed, and allocated again.
  const p = rt.lin_alloc(8, 4);
  rt.lin_obj_set(p, old);
  rt.lin_obj_set(p + 7, old);
  rt.lin_dealloc(p, 8, 4);
  assert.equal(rt.lin_alloc(8, 4), p);
  assert.equal(rt.lin_obj_get(p), undefined);
  assert.equal(rt.lin_obj_get(p + 7), undefined);
  // What is made there is new.
  rt.made(p).s = "new";
  assert.equal(old.s, "old");
  // The neighbours are not touched, and neither is the first byte after it.
  const next = rt.lin_alloc(8, 4);
  rt.lin_obj_set(next, old);
  rt.lin_dealloc(p, 8, 4);
  assert.equal(rt.lin_obj_get(next), old);

  // A block whose bytes moved there shows them, and no object.
  rt.lin_obj_set(next + 2, old);
  rt.lin_dealloc(next, 8, 4);
  const at = bytesAt(2);
  assert.equal(at, next + 2);
  assert.equal(rt.lin_obj_get(at), undefined);

  // One that shrinks gives the rest away, and one that moves takes them along.
  const q = rt.lin_alloc(16, 4);
  rt.lin_obj_set(q, old);
  rt.lin_obj_set(q + 12, old);
  assert.equal(rt.lin_realloc(q, 16, 4, 8), q);
  assert.equal(rt.lin_obj_get(q + 12), undefined);
  assert.equal(rt.lin_obj_get(q), old);
  rt.lin_alloc(8, 4);
  rt.lin_alloc(8, 4);
  const moved = rt.lin_realloc(q, 8, 4, 64);
  assert.notEqual(moved, q);
  assert.equal(rt.lin_obj_get(moved), old);
  assert.equal(rt.lin_obj_get(q), undefined);

  // Bytes that are written over one, by a copy or a fill, are all that is there.
  const [from, to] = [rt.lin_alloc(16, 4), rt.lin_alloc(16, 4)];
  rt.lin_obj_set(from + 4, old);
  rt.lin_obj_set(to, old);
  rt.lin_obj_set(to + 12, old);
  rt.lin_copy(to, from, 12);
  assert.deepEqual([0, 4, 12].map((i) => rt.lin_obj_get(to + i)), [undefined, old, old]);
  rt.lin_copy(to + 4, to, 12);
  assert.deepEqual([0, 4, 8, 12].map((i) => rt.lin_obj_get(to + i)), [undefined, undefined, old, undefined]);
  rt.lin_write_bytes(to, 0, 16);
  assert.equal(rt.lin_obj_get(to + 8), undefined);

  // The stack is used again all the time.
  const sp = rt.sp;
  const local = rt.sp_alloc(8, 4);
  rt.lin_obj_set(local, old);
  rt.sp_restore(sp);
  assert.equal(rt.sp_alloc(8, 4), local);
  assert.equal(rt.lin_obj_get(local), undefined);

  // A byte that replaces one in a block that moved.
  const block = rt.alloc(4, 1);
  block.buf[1] = old;
  rt.to_linear(block, 1);
  assert.equal(block.buf[1], old);
  block.buf[1] = 5;
  assert.equal(block.buf[1], 5);
});
