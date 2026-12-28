import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  FieldKind,
  LengthUnit,
  NV_ROW_INDEX_PAGE_LEN,
  SceneReader,
  TableReader,
  decodeLength,
  extractBits,
  extractSigned,
  field,
  rgba,
} from '../src/index.ts';
import type { SceneLayout,  } from '../src/index.ts';
import {
  SCHEMA,
  VISUAL,
  OPACITY,
  Z,
  VISIBLE,
  WIDTH,
  COLOR,
  LABEL,
  SCALE,
  ROWS,
  words,
  WASM32,
  NODE_ROW_BYTES,
  CAP,
  NODE_ID,
  DENSE_SLOT,
  SPARSE_SLOT,
  linearMemory,
  open,
  expectScene,
  slabs,
} from './scene_fixture.ts';

test('field specs, lengths, colors', () => {
  assert.equal(extractBits(field(0, FieldKind.U32, 8, 8), 0xabcd_1234), 0x12);
  assert.equal(extractBits(field(0, FieldKind.U32), 0xabcd_1234), 0xabcd_1234);
  assert.equal(extractSigned(field(0, FieldKind.I32, 0, 3), 7), -1);
  assert.equal(extractSigned(field(0, FieldKind.I32, 0, 3), 4), -4);
  assert.equal(extractSigned(field(0, FieldKind.I32), 0x8000_0000), -0x8000_0000);
  assert.equal(extractSigned(field(0, FieldKind.I32, 31, 1), 0x8000_0000), -1);
  assert.ok(LABEL.fits(5) && !LABEL.fits(4));
  assert.deepEqual(decodeLength(0x3f80_0000), { unit: LengthUnit.Points, value: 1 });
  assert.deepEqual(decodeLength(0x4248_0001), { unit: LengthUnit.Percent, value: 50 });
  assert.deepEqual(decodeLength(2), { unit: LengthUnit.Auto, value: 0 });
  assert.deepEqual(decodeLength(0x3f80_0003), { unit: LengthUnit.Auto, value: 0 });
  assert.deepEqual(decodeLength(0x4248_0006), { unit: LengthUnit.Cqw, value: 50 });
  assert.deepEqual(decodeLength(0x41c8_000a), { unit: LengthUnit.Cqh, value: 25 });
  assert.deepEqual(decodeLength(0x4120_000e), { unit: LengthUnit.Cqi, value: 10 });
  assert.deepEqual(decodeLength(0x4296_0012), { unit: LengthUnit.Cqb, value: 75 });
  assert.deepEqual(decodeLength(0x4248_0016), { unit: LengthUnit.Vw, value: 50 });
  assert.deepEqual(decodeLength(0x42c8_001e), { unit: LengthUnit.Dvh, value: 100 });
  assert.deepEqual(decodeLength(0x0000_0032), { unit: LengthUnit.MinContent, value: 0 });
  assert.deepEqual(decodeLength(0x0000_0036), { unit: LengthUnit.MaxContent, value: 0 });
  assert.deepEqual(decodeLength(0x43a0_003a), { unit: LengthUnit.FitContent, value: 320 });
  assert.deepEqual(decodeLength(0x0003_003e), { unit: LengthUnit.Calc, value: 0 });
  assert.deepEqual(rgba(0x8040_2010), { r: 0x10, g: 0x20, b: 0x40, a: 0x80 });
});

test('dense and sparse tables, bounds and invalid shapes', () => {
  const t = new TableReader({
    key: VISUAL,
    slot: 4,
    words: 6,
    rowCount: 2,
    rows: words(ROWS),
    dirtyOwners: words([0x0100_0001]),
    dirtyCount: 1,
    detachedOwners: words([0x0100_0002]),
    detachedCount: 1,
  });
  assert.ok(!t.isSparse && t.key.equals(VISUAL) && t.slot === 4);
  assert.equal(t.u32(0, OPACITY), 200);
  assert.equal(t.i32(0, Z), -3);
  assert.equal(t.i32(1, Z), 2047);
  assert.ok(t.bool(0, VISIBLE) && !t.bool(1, VISIBLE));
  assert.deepEqual(t.length(0, WIDTH), { unit: LengthUnit.Percent, value: 50 });
  assert.equal(t.length(1, WIDTH).unit, LengthUnit.Auto);
  assert.equal(rgba(t.color(0, COLOR)).a, 0x80);
  assert.deepEqual(t.str(0, LABEL), { offset: 0, len: 3 });
  assert.equal(t.f32(0, SCALE), 1.5);
  assert.ok(Object.is(t.f32(1, SCALE), -0));
  assert.equal(t.u32(1, field(5, FieldKind.U32)), 0x8000_0000, 'u32 stays unsigned');
  assert.equal(t.dirtyOwner(0), 0x0100_0001);
  assert.equal(t.detachedOwner(0), 0x0100_0002);
  assert.equal(t.rowOf(1), 1);
  assert.equal(t.rowOf(2), null);
  assert.equal(t.owner(1), 1);
  assert.throws(() => t.u32(2, OPACITY), RangeError);
  assert.throws(() => t.word(0, 6), RangeError);
  assert.throws(() => t.str(0, field(5, FieldKind.Str)), RangeError);
  assert.throws(() => t.dirtyOwner(1), RangeError);
  assert.throws(() => t.detachedOwner(1), RangeError);

  const sp = TableReader.sparse({ key: VISUAL, slot: 0, words: 2, rows: words([1, 2, 3, 4]), owners: [0x0100_0007, 0x0200_0003] });
  assert.equal(sp.rowOfNode(3), 1);
  assert.equal(sp.rowOf(0x0100_0003), null, 'stale generation of a live slot');
  assert.equal(sp.owner(0), 0x0100_0007);
  // Rows spread over pages: node 7 (directory slot 0) and node 0x10203 (directory slot 0x102).
  const far = TableReader.sparse({ key: VISUAL, slot: 0, words: 1, rows: words([5, 6]), owners: [7, 0x10203] });
  assert.equal(far.rowOfNode(0x10203), 1);
  assert.equal(far.rowOfNode(0x10204), null, 'empty entry in a present page');
  assert.equal(far.rowOfNode(0x203), null, 'absent page between present ones');
  assert.throws(() => TableReader.sparse({ key: VISUAL, slot: 0, words: 1, rows: words([5, 6]), owners: [7, 0x0100_0007] }), RangeError);
  assert.throws(() => new TableReader({ key: VISUAL, slot: 0, words: 1, rowCount: 1, rows: words([5]), owners: words([7]) }), RangeError);
  assert.throws(
    () => new TableReader({
      key: VISUAL, slot: 0, words: 1, rowCount: 1, rows: words([5]), owners: words([7]),
      rowIndexDir: words([0]), rowIndexPages: words(new Array<number>(NV_ROW_INDEX_PAGE_LEN - 1).fill(0)),
    }),
    RangeError,
    'a partial page alone is no row index',
  );
  // Hostile published indices: an entry past rowCount, a page id past the pages, a partial tail page.
  const pageWords = new Array<number>(NV_ROW_INDEX_PAGE_LEN + 3).fill(0);
  pageWords[1] = 9;
  const hostile = new TableReader({
    key: VISUAL, slot: 0, words: 1, rowCount: 1, rows: words([5]), owners: words([1]),
    rowIndexDir: words([0, 1]), rowIndexPages: words(pageWords),
  });
  assert.equal(hostile.rowOfNode(1), null, 'row + 1 past rowCount');
  assert.equal(hostile.rowOfNode(NV_ROW_INDEX_PAGE_LEN), null, 'partial tail page is unreachable');
  for (const bad of [NaN, 0.5, -1, 2 ** 32]) assert.equal(hostile.rowOf(bad), null, `sparse rowOf ${bad}`);
  assert.ok(sp.isSparse);
  assert.equal(sp.rowOf(0x0200_0003), 1);
  assert.equal(sp.rowOf(1), null);
  assert.throws(() => new TableReader({ key: VISUAL, slot: 0, words: 2, rowCount: 3, rows: words([1, 2, 3, 4]) }), RangeError);
  assert.throws(() => new TableReader({ key: VISUAL, slot: 0, words: 33, rowCount: 0, rows: words([]) }), RangeError);
  assert.throws(() => new TableReader({ key: VISUAL, slot: 0, words: 0, rowCount: 0, rows: words([]) }), RangeError);
  assert.throws(() => new TableReader({ key: VISUAL, slot: 0, words: 2, rowCount: 2, rows: words([1, 2, 3, 4]), owners: words([1]) }), RangeError);
  assert.throws(() => new TableReader({ key: VISUAL, slot: 0, words: 2, rowCount: 0, rows: words([]), dirtyCount: 2 }), RangeError);
  assert.throws(() => new TableReader({ key: VISUAL, slot: 0, words: 2, rowCount: 0, rows: words([]), detachedCount: 2 }), RangeError);
});

test('a dead row is never validated and never live', () => {
  const f = linearMemory();
  const row3 = f.at.rows! + 3 * NODE_ROW_BYTES;
  f.mem.setUint32(row3 + 24, 99, true); // child_len way outside the slab
  f.mem.setUint8(row3 + 31, 0); // ... but dead
  const s = open(f);
  assert.ok(!s.isLive(3));
  assert.equal(s.childCount(3), 0);
  assert.equal(s.indexOf(NODE_ID(3, 1)), -1, 'dead slot');
  assert.deepEqual(s.scrollShift(3), [0, 0]);
  // Its stale `table_set` bit still names the sparse table: a dead slot resolves no row.
  assert.ok(s.hasTable(3, SPARSE_SLOT));
  assert.equal(s.rowOf(s.tableAtSlot(SPARSE_SLOT), 3), -1, 'dead slot with stale table bits');
});

test('a recycled slot never resolves the previous owner\'s sparse row', () => {
  const f = linearMemory();
  f.mem.setUint8(f.at.rows! + 3 * NODE_ROW_BYTES + 28, 2); // node 3 now generation 2; owner says 1
  const s = open(f);
  assert.ok(s.isLive(3));
  assert.equal(s.rowOf(s.tableAtSlot(SPARSE_SLOT), 3), -1, 'owner generation checked');
  assert.equal(s.rowOf(s.tableAtSlot(SPARSE_SLOT), 1), 1, 'current owner still resolves');
});

test('an empty table with a dangling owners pointer is dense', () => {
  const f = linearMemory();
  const sparseView = f.mem.getUint32(f.view + WASM32.tables, true) + WASM32.tableView.stride;
  f.mem.setUint32(sparseView + WASM32.tableView.rowCount, 0, true); // owners stays non-null
  const t = open(f).tableAtSlot(SPARSE_SLOT)!;
  assert.equal(t.rowCount, 0);
  assert.equal(t.isSparse, false, 'row_count 0 is dense, like C++ is_sparse()');
  assert.equal(t.rowOfNode(1), null);
});

test('hardening: specs, NaN / fractional / Infinity arguments, hostile tables, BOM text', () => {
  for (const [w, k, sh, b] of [
    [0, FieldKind.U32, 24, 16], [0, FieldKind.U32, 0, 0], [0, FieldKind.I32, 0, 33], [0, FieldKind.I32, 31, 2],
    [32, FieldKind.U32, 0, 32], [31, FieldKind.Str, 0, 32], [0.5, FieldKind.U32, 0, 8], [0, FieldKind.U32, NaN, 8],
    [0, FieldKind.U32, 0, Infinity], [-1, FieldKind.U32, 0, 8], [0, 14 as FieldKind, 0, 8],
  ] as const) {
    assert.throws(() => field(w, k, sh, b), RangeError, `bad spec ${w}/${sh}/${b}/${k}`);
  }
  const t = new TableReader({ key: VISUAL, slot: 0, words: 6, rowCount: 2, rows: words(ROWS) });
  assert.throws(() => t.u32(0, field(6, FieldKind.U32)), RangeError, 'field past row');
  assert.throws(() => t.i32(0, field(31, FieldKind.I32)), RangeError, 'i32 field past row');
  assert.throws(() => t.str(0, field(3, FieldKind.U32)), RangeError, 'str of a non-string spec');
  assert.throws(() => t.str(0, field(5, FieldKind.Str)), RangeError, 'str past the row');
  assert.deepEqual(t.str(0, LABEL), { offset: 0, len: 3 });
  for (const bad of [NaN, 0.5, Infinity, -1]) {
    assert.throws(() => t.word(bad, 0), RangeError, `row ${bad}`);
    assert.throws(() => t.word(0, bad), RangeError, `word ${bad}`);
    assert.throws(() => t.owner(bad), RangeError, `owner ${bad}`);
    assert.equal(t.rowOf(bad), null, `rowOf ${bad}`);
    assert.throws(() => new TableReader({ key: VISUAL, slot: 0, words: 6, rowCount: bad, rows: words(ROWS) }), RangeError);
    assert.throws(() => new TableReader({ key: VISUAL, slot: 0, words: 6, rowCount: 0, rows: words([]), dirtyCount: bad }), RangeError);
    assert.throws(() => new TableReader({ key: VISUAL, slot: 0, words: 6, rowCount: 0, rows: words([]), detachedCount: bad }), RangeError);
    assert.throws(() => new TableReader({ key: VISUAL, slot: 0, words: bad, rowCount: 0, rows: words([]) }), RangeError);
  }
  // A plain object literal is not a FieldSpec (nominal class), so it cannot smuggle a bad shift in.
  const forged = { word: 0, shift: 40, bits: 8, kind: FieldKind.U32 } as unknown as ReturnType<typeof field>;
  assert.throws(() => t.u32(0, forged), TypeError);

  const f = linearMemory();
  const s = open(f);
  for (const bad of [NaN, 0.5, 2.5, Infinity, -1]) {
    assert.throws(() => s.textBytes(bad, 1), RangeError, `text offset ${bad}`);
    assert.throws(() => s.textBytes(0, bad), RangeError, `text len ${bad}`);
    assert.throws(() => s.generation(bad), RangeError, `generation ${bad}`);
    assert.throws(() => s.rect(bad), RangeError, `rect ${bad}`);
    assert.throws(() => s.childId(1, bad), RangeError, `child ${bad}`);
    assert.throws(() => s.dirtyIndex(bad), RangeError, `dirty ${bad}`);
    assert.throws(() => s.movedIndex(bad), RangeError, `moved ${bad}`);
    assert.throws(() => s.removedId(bad), RangeError, `removed ${bad}`);
    assert.throws(() => s.dirtyResource(bad), RangeError, `resource ${bad}`);
    assert.ok(!s.isLive(bad), `isLive ${bad}`);
    assert.ok(!s.hasTable(bad, DENSE_SLOT) && !s.hasTable(1, bad), `hasTable ${bad}`);
    assert.deepEqual(s.scrollShift(bad), [0, 0], `scrollShift ${bad}`);
    assert.equal(s.childCount(bad), 0, `childCount ${bad}`);
    assert.equal(s.tableAtSlot(bad), null, `tableAtSlot ${bad}`);
  }
  assert.throws(() => s.generation(CAP), RangeError);
  expectScene('missingSlab', () => SceneReader.fromLinearMemory(f.memory, f.view + 0.5, WASM32, SCHEMA), 'fractional view');
  expectScene('missingSlab', () => SceneReader.fromLinearMemory(f.memory, NaN, WASM32, SCHEMA), 'NaN view');
  for (const bad of [NaN, 0.5, -1, Infinity, 2 ** 32]) {
    expectScene('missingSlab', () => new SceneReader(slabs({ nodeCapacity: bad, rows: new DataView(new ArrayBuffer(0)), rects: new DataView(new ArrayBuffer(0)) })), `nodeCapacity ${bad}`);
  }
  // Layout strides below 1 are rejected before any arithmetic.
  for (const table of [0, -52, NaN, 0.5]) {
    const bad: SceneLayout = { ...WASM32, tableView: { ...WASM32.tableView, stride: table } };
    expectScene('missingSlab', () => open(f, bad), `table stride ${table}`);
  }
  // Hostile wasm32 table words are rejected before any arithmetic.
  const hostile = linearMemory(0x8000_0000);
  hostile.mem.setUint32(hostile.at.tables! + WASM32.tableView.rowCount, 0x8000_0000, true);
  expectScene('invalidTable', () => open(hostile), 'hostile words');
  // A leading BOM is scene text, never stripped.
  const bom = linearMemory();
  new Uint8Array(bom.memory).set([0xef, 0xbb, 0xbf, 0xef, 0xbb, 0xbf, 0x78], bom.at.text);
  const b = open(bom);
  assert.equal(b.text(0, 7), '\ufeff\ufeffx');
  assert.equal(b.text(0, 3), '\ufeff');
});

test('param overrides validation and O(log N) lookup', () => {
  const mk = (entries: readonly (readonly [number, number, number, number, number, number, number, number])[]) => {
    const dv = new DataView(new ArrayBuffer(entries.length * 32));
    entries.forEach(([node, kind, lo, hi, v0, v1, v2, v3], i) => {
      const at = i * 32;
      dv.setUint32(at, node, true);
      dv.setUint32(at + 4, kind, true);
      dv.setUint32(at + 8, lo, true);
      dv.setUint32(at + 12, hi, true);
      if (kind === 5) dv.setInt32(at + 16, v0, true); else dv.setFloat32(at + 16, v0, true);
      dv.setFloat32(at + 20, v1, true);
      dv.setFloat32(at + 24, v2, true);
      dv.setFloat32(at + 28, v3, true);
    });
    return dv;
  };
  const n1 = NODE_ID(1, 1), n2 = NODE_ID(2, 2), nHi = NODE_ID(2, 0x80);
  const valid = mk([
    [n1, 0, 10, 0, 0.75, 0, 0, 0],
    [n1, 5, 20, 0, -19, 0, 0, 0],
    [n2, 1, 10, 0, 1.5, 2.5, 0, 0],
    [nHi, 0, 30, 0, 4.25, 0, 0, 0],
  ]);
  const s = new SceneReader(slabs({ paramOverrides: valid }));
  assert.equal(s.paramOverrideCount, 4);
  assert.deepEqual(s.paramOverridesRange(n1), [0, 2]);
  assert.deepEqual(s.paramOverridesRange(n2), [2, 3]);
  assert.deepEqual(s.paramOverridesRange(nHi), [3, 4]);
  assert.deepEqual(s.paramOverridesRange((0x80 << 24) | 2), [3, 4], 'signed high-bit nodeId coerces to u32');
  assert.deepEqual(s.paramOverridesRange(NODE_ID(3, 1)), [2, 2]);
  assert.deepEqual(s.paramOverridesRange(NODE_ID(3, 3)), [3, 3]);
  assert.equal(s.paramOverrideNodeId(0), n1);
  assert.equal(s.paramOverrideKind(0), 0);
  assert.equal(s.paramOverrideKey(0).lo, 10);
  assert.equal(s.paramOverrideFloat(0, 0), 0.75);
  assert.equal(s.paramOverrideInt(1), -19);
  const seen: number[] = [];
  s.forEachParamOverride(n1, (idx) => seen.push(idx));
  assert.deepEqual(seen, [0, 1]);
  expectScene('missingSlab', () => new SceneReader(slabs({ paramOverrides: mk([[n1, 6, 1, 0, 0, 0, 0, 0]]) })), 'bad kind');
  expectScene('missingSlab', () => new SceneReader(slabs({ paramOverrides: mk([[n2, 0, 1, 0, 0, 0, 0, 0], [n1, 0, 1, 0, 0, 0, 0, 0]]) })), 'unsorted');
  expectScene('missingSlab', () => new SceneReader(slabs({ paramOverrides: mk([[n1, 0, 5, 0, 0, 0, 0, 0], [n1, 0, 5, 0, 0, 0, 0, 0]]) })), 'duplicate key');
});
