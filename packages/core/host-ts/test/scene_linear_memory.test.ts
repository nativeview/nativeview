import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  Key64,
  NVE_OVERLAY_ITEM_LAYOUT,
  NVE_ROW_INDEX_PAGE_LEN,
  NVE_SCENE_VIEW_LAYOUT,
  NVE_SCROLL_OFFSET_LAYOUT,
  NVE_TABLE_COMMAND_LAYOUT,
  SceneReader,
} from '../src/index.ts';
import {
  SCHEMA,
  VISUAL,
  OPACITY,
  LABEL,
  WASM32,
  NODE_ROW_BYTES,
  LAYOUT_RECT_BYTES,
  PRIMARY_SLOT_NONE,
  CAP,
  MEMORY_BYTES,
  NODE_ID,
  DENSE_SLOT,
  SPARSE_SLOT,
  linearMemory,
  open,
  expectScene,
  slabs,
} from './scene_fixture.ts';

test('wasm32 scene layout offsets are locked', () => {
  assert.deepEqual(
    [
      WASM32.schemaHash,
      WASM32.frameId,
      WASM32.nodeCapacity,
      WASM32.paragraphCount,
      WASM32.commandCount,
      WASM32.commandBytesLen,
      WASM32.overlayCount,
      WASM32.rows,
      WASM32.rects,
      WASM32.tables,
      WASM32.movedIndices,
      WASM32.nodeToParagraph,
      WASM32.paragraphs,
      WASM32.paragraphRuns,
      WASM32.paragraphText,
      WASM32.commands,
      WASM32.commandBytes,
      WASM32.overlays,
      WASM32.facts,
      WASM32.factCount,
    ],
    [0, 8, 16, 56, 68, 72, 76, 80, 84, 104, 116, 120, 124, 128, 132, 136, 140, 144, 148, 152],
  );
  assert.deepEqual(
    [WASM32.sceneFact.size, WASM32.sceneFact.factId, WASM32.sceneFact.stride, WASM32.sceneFact.count, WASM32.sceneFact.data],
    [24, 0, 8, 12, 16],
  );
  assert.deepEqual([WASM32.tableView.stride, WASM32.tableView.rows, WASM32.tableView.rowIndexPages], [52, 32, 48]);
  assert.equal(NODE_ROW_BYTES, 32);
  assert.equal(LAYOUT_RECT_BYTES, 16);
  assert.equal(NVE_SCROLL_OFFSET_LAYOUT.size, 12);
  assert.equal(NVE_TABLE_COMMAND_LAYOUT.size, 24);
  assert.equal(NVE_OVERLAY_ITEM_LAYOUT.size, 32);
  assert.equal(NVE_OVERLAY_ITEM_LAYOUT.backdropColor, 24);
  assert.equal(NVE_OVERLAY_ITEM_LAYOUT.anchorNodeId, 28);
  assert.equal(NVE_SCENE_VIEW_LAYOUT.size, 160);
});

test('scene from wasm32 linear memory', () => {
  const s = open(linearMemory());
  assert.equal(s.frameId.toBigInt(), 0xffff_0000_0000_0007n, 'frame id above 2^53 exact');
  assert.equal(s.nodeCapacity, CAP);
  assert.equal(s.sceneEpoch, 9);
  assert.deepEqual([s.dirtyCount, s.movedCount, s.removedCount, s.dirtyResourceCount, s.scrollCount], [2, 1, 1, 2, 2]);
  // rows
  assert.ok(!s.isLive(0) && s.isLive(1) && s.isLive(3));
  for (const bad of [CAP, -1, NaN, 0.5]) assert.ok(!s.isLive(bad), `isLive ${bad}`);
  assert.equal(s.generation(2), 2);
  assert.equal(s.primarySlot(1), DENSE_SLOT);
  assert.equal(s.primarySlot(2), PRIMARY_SLOT_NONE);
  assert.equal(s.effects(2), 3);
  assert.equal(s.flags(2), 1);
  assert.equal(s.parentId(2), NODE_ID(1, 1));
  assert.equal(s.parentId(1), 0);
  assert.equal(s.nodeId(2), 0x0200_0002);
  assert.ok(s.hasTable(1, DENSE_SLOT) && s.hasTable(1, SPARSE_SLOT) && !s.hasTable(2, SPARSE_SLOT) && !s.hasTable(3, DENSE_SLOT));
  assert.ok(!s.hasTable(1, 128) && !s.hasTable(1, -1) && !s.hasTable(0, DENSE_SLOT) && !s.hasTable(CAP, DENSE_SLOT));
  // stale / dead ids
  assert.equal(s.indexOf(NODE_ID(2, 2)), 2);
  assert.equal(s.indexOf(NODE_ID(2, 1)), -1, 'stale generation');
  assert.equal(s.indexOf(NODE_ID(0, 0)), -1, 'null node');
  assert.equal(s.indexOf(NODE_ID(CAP, 1)), -1, 'index past capacity');
  // rects
  assert.deepEqual(s.rect(1), [1, 2, 300, 400]);
  assert.deepEqual(s.rect(2), [-5, 0.5, 10, 20]);
  assert.deepEqual(s.rect(3), [7, 8, 9, 10]);
  // scroll
  assert.deepEqual(s.scrollShift(1), [1.5, -2]);
  assert.deepEqual(s.scrollShift(2), [3, 4]);
  assert.deepEqual(s.scrollShift(3), [0, 0]);
  assert.deepEqual(s.scrollShift(0), [0, 0]);
  // children
  assert.equal(s.childCount(1), 2);
  assert.equal(s.childCount(2), 0);
  assert.equal(s.childCount(0), 0);
  assert.equal(s.childId(1, 0), NODE_ID(2, 2));
  assert.equal(s.childId(1, 1), NODE_ID(3, 1));
  assert.throws(() => s.childId(1, 2), RangeError);
  assert.throws(() => s.childId(2, 0), RangeError);
  // change sets
  assert.deepEqual([s.dirtyIndex(0), s.dirtyIndex(1), s.movedIndex(0), s.removedId(0), s.dirtyResource(0), s.dirtyResource(1)], [1, 3, 2, 42, 10, 20]);
  assert.throws(() => s.dirtyIndex(2), RangeError);
  assert.throws(() => s.movedIndex(1), RangeError);
  assert.throws(() => s.removedId(1), RangeError);
  assert.throws(() => s.dirtyResource(2), RangeError);
  // text
  assert.equal(s.text(0, 3), 'hé');
  assert.equal(s.text(3, 4), '🚀');
  assert.equal(s.text(7, 0), '');
  assert.throws(() => s.text(2, 1), RangeError);
  assert.throws(() => s.text(4, 3), RangeError);
  assert.throws(() => s.text(7, 1), RangeError);
  // dense table: row == node slot
  const dense = s.findTable(VISUAL);
  assert.ok(dense && !dense.isSparse && dense.slot === DENSE_SLOT);
  assert.equal(s.tableAtSlot(DENSE_SLOT), dense);
  assert.equal(s.rowOf(dense, 1), 1);
  assert.equal(s.rowOf(dense, 2), 2);
  assert.equal(s.rowOf(dense, 3), -1, 'node 3 has no dense table');
  assert.equal(dense.u32(s.rowOf(dense, 1), OPACITY), 200);
  assert.equal(s.str(dense, 1, LABEL), 'hé');
  assert.equal(dense.dirtyRow(0), 2);
  // sparse table behind rowIndexDir / rowIndexPages
  const sparse = s.findTable(new Key64(1, 2));
  assert.ok(sparse?.isSparse && sparse.slot === SPARSE_SLOT);
  assert.equal(s.tableAtSlot(SPARSE_SLOT), sparse);
  assert.equal(s.rowOf(sparse, 3), 0);
  assert.equal(s.rowOf(sparse, 1), 1);
  assert.equal(s.rowOf(sparse, 2), -1, 'node 2 has no sparse table');
  assert.equal(sparse.word(s.rowOf(sparse, 1), 0), 3);
  assert.equal(sparse.rowOfNode(NVE_ROW_INDEX_PAGE_LEN), null, 'directory entry is NVE_ROW_INDEX_NO_PAGE');
  assert.equal(sparse.rowOfNode(2), null, 'empty entry in a present page');
  assert.equal(sparse.rowOfNode(2 * NVE_ROW_INDEX_PAGE_LEN), null, 'past the directory');
  assert.equal(s.rowOf(null, 1), -1);
  assert.equal(s.findTable(new Key64(3, 0)), null);
  assert.equal(s.tableAtSlot(4), null);
  assert.equal(s.tableAtSlot(128), null);
  assert.equal(s.tableAtSlot(NaN), null);
});

test('scene rejections', () => {
  const f0 = linearMemory();
  expectScene('schemaMismatch', () => SceneReader.fromLinearMemory(f0.memory, f0.view, WASM32, new Key64(1, 0)), 'schema');
  expectScene('invalidTable', () => open(linearMemory(40)), 'table words');
  for (const name of ['rows', 'rects', 'children', 'dirty', 'moved', 'removed', 'scroll', 'resources', 'text'] as const) {
    const f = linearMemory();
    const off = { rows: WASM32.rows, rects: WASM32.rects, children: WASM32.childrenSlab, dirty: WASM32.dirtyIndices, moved: WASM32.movedIndices, removed: WASM32.removedIds, scroll: WASM32.scrollOffsets, resources: WASM32.dirtyResources, text: WASM32.textSlab }[name];
    f.mem.setUint32(f.view + off, 0, true);
    expectScene('missingSlab', () => open(f), `null ${name} slab`);
  }
  const oob = linearMemory();
  oob.mem.setUint32(oob.view + WASM32.textSlabLen, 0xffff_fff0, true);
  expectScene('missingSlab', () => open(oob), 'text past memory');
  const oobRows = linearMemory();
  oobRows.mem.setUint32(oobRows.view + WASM32.nodeCapacity, 0xffff_ffff, true);
  expectScene('missingSlab', () => open(oobRows), 'capacity past memory');
  const tail = linearMemory();
  tail.mem.setUint32(tail.view + WASM32.rows, MEMORY_BYTES - 8, true);
  expectScene('missingSlab', () => open(tail), 'rows slab overruns memory end');
  expectScene('missingSlab', () => SceneReader.fromLinearMemory(f0.memory, MEMORY_BYTES - 2, WASM32, SCHEMA), 'view past memory');
  const hugeTables = linearMemory();
  hugeTables.mem.setUint32(hugeTables.view + WASM32.tables, MEMORY_BYTES - 8, true);
  expectScene('invalidTable', () => open(hugeTables), 'tables past memory');
  const child = linearMemory();
  child.mem.setUint32(child.at.rows! + NODE_ROW_BYTES + 24, 3, true);
  // Child ranges are checked on read, so opening stays O(changed + tables).
  expectScene('missingSlab', () => open(child).childCount(1), 'child range outside slab');
  const childOff = linearMemory();
  childOff.mem.setUint32(childOff.at.rows! + NODE_ROW_BYTES + 20, 0xffff_ffff, true);
  expectScene('missingSlab', () => open(childOff).childId(1, 0), 'child offset outside slab');
  const dirty = linearMemory();
  dirty.mem.setUint32(dirty.at.dirty! + 4, CAP, true);
  expectScene('missingSlab', () => open(dirty), 'dirty index >= capacity');
  const moved = linearMemory();
  moved.mem.setUint32(moved.at.moved!, CAP, true);
  expectScene('missingSlab', () => open(moved), 'moved index >= capacity');
  const unsorted = linearMemory();
  unsorted.mem.setUint32(unsorted.at.scroll!, NODE_ID(2, 2), true);
  expectScene('missingSlab', () => open(unsorted), 'unsorted scroll offsets');
  const dupScroll = linearMemory();
  dupScroll.mem.setUint32(dupScroll.at.scroll! + 12, NODE_ID(1, 1), true);
  expectScene('missingSlab', () => open(dupScroll), 'duplicate scroll offsets');
  const resources = linearMemory();
  resources.mem.setUint32(resources.at.resources!, 30, true);
  expectScene('missingSlab', () => open(resources), 'unsorted dirty resources');
  const dupTable = linearMemory();
  dupTable.mem.setUint32(dupTable.at.tables! + WASM32.tableView.stride + WASM32.tableView.slot, DENSE_SLOT, true);
  expectScene('invalidTable', () => open(dupTable), 'duplicate table slot');
  const slot = linearMemory();
  slot.mem.setUint32(slot.at.tables! + WASM32.tableView.slot, 128, true);
  expectScene('invalidTable', () => open(slot), 'table slot past 127');
  const shortRows = linearMemory();
  shortRows.mem.setUint32(shortRows.at.tables! + WASM32.tableView.rowCount, 0xffff, true);
  expectScene('missingSlab', () => open(shortRows), 'table rows past memory');
  const noIndex = linearMemory();
  noIndex.mem.setUint32(noIndex.at.tables! + WASM32.tableView.stride + WASM32.tableView.rowIndexPageCount, 0, true);
  expectScene('invalidTable', () => open(noIndex), 'sparse table without a row index page');
  const utf = linearMemory();
  utf.mem.setUint8(utf.at.text!, 0xc0);
  utf.mem.setUint8(utf.at.text! + 1, 0xaf);
  expectScene('invalidUtf8', () => open(utf), 'bad utf8');
  const raggedChildren = new DataView(new ArrayBuffer(6));
  expectScene('missingSlab', () => new SceneReader(slabs({ childrenSlab: raggedChildren })), 'children slab not a whole number of u32');
  expectScene('missingSlab', () => new SceneReader(slabs({ nodeCapacity: 2, rows: new DataView(new ArrayBuffer(NODE_ROW_BYTES)) })), 'short rows slab');
  expectScene('missingSlab', () => new SceneReader(slabs({ nodeCapacity: 2, rects: new DataView(new ArrayBuffer(LAYOUT_RECT_BYTES)) })), 'short rects slab');
  expectScene('schemaMismatch', () => new SceneReader(slabs({ schemaHash: new Key64(9, 9) })), 'constructor schema');
});

/** Minimal valid `SceneSlabs` (one node slot) with overrides. */
