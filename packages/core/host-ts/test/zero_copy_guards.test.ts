import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  EventBatchBuilder,
  Key64,
  NV_INTERACTION_EVENT,
  NV_LAYOUT_RECT_LAYOUT as RECT,
  NV_NODE_ROW_FLAG_LIVE,
  NV_NODE_ROW_LAYOUT as ROW,
  NV_OVERLAY_FLAG_LIGHT_DISMISS as LD,
  NV_OVERLAY_FLAG_MODAL as MODAL,
  NV_OVERLAY_ITEM_LAYOUT as OVL,
  NV_TABLE_INTERACTION,
  NV_TOP_LAYER_STATE_HOISTED as HOISTED,
  NV_TRACKPAD_PHASE,
  OverlayPress,
  SceneReader,
  TopLayerTreeScratch,
  WireReader,
  WireWriter,
  decodeOptRawBytes,
  encodeOptRawBytes,
  encodeOptRawStr,
  sceneFactEntries,
} from '../src/index.ts';

interface CopyCounts {
  abSlice: number;
  u8Slice: number;
  textEncode: number;
}

function measureCopies(fn: () => void): CopyCounts {
  const counts: CopyCounts = { abSlice: 0, u8Slice: 0, textEncode: 0 };
  const origAbSlice = ArrayBuffer.prototype.slice;
  const origU8Slice = Uint8Array.prototype.slice;
  const origEncode = TextEncoder.prototype.encode;
  ArrayBuffer.prototype.slice = function (this: ArrayBuffer, start?: number, end?: number): ArrayBuffer {
    counts.abSlice += 1;
    return origAbSlice.call(this, start, end);
  };
  Uint8Array.prototype.slice = function (this: Uint8Array, start?: number, end?: number): Uint8Array<ArrayBuffer> {
    counts.u8Slice += 1;
    return origU8Slice.call(this, start, end);
  };
  TextEncoder.prototype.encode = function (this: TextEncoder, input?: string): Uint8Array<ArrayBuffer> {
    counts.textEncode += 1;
    return origEncode.call(this, input);
  };
  try {
    fn();
  } finally {
    ArrayBuffer.prototype.slice = origAbSlice;
    Uint8Array.prototype.slice = origU8Slice;
    TextEncoder.prototype.encode = origEncode;
  }
  return counts;
}

test('zero-copy guard (#16): OverlaySlab performs 0 ArrayBuffer.slice calls in steady-state scratch and borrowed modes', () => {
  const CAP = 12;
  const SCHEMA = new Key64(0x54181c0e, 0x9ca6e2d1);
  const rows = new DataView(new ArrayBuffer(CAP * ROW.size));
  const rects = new DataView(new ArrayBuffer(CAP * RECT.size));
  for (let i = 1; i < CAP; i += 1) {
    rows.setUint32(i * ROW.size + ROW.parent, i === 1 ? 0 : 1, true);
    rows.setUint8(i * ROW.size + ROW.primarySlot, 0xff);
    rows.setUint8(i * ROW.size + ROW.flags, NV_NODE_ROW_FLAG_LIVE);
    rects.setFloat32(i * RECT.size + RECT.width, 100, true);
    rects.setFloat32(i * RECT.size + RECT.height, 100, true);
  }
  const items = new DataView(new ArrayBuffer(4 * OVL.size));
  const tl = new Uint8Array(CAP);
  for (let k = 0; k < 4; k += 1) {
    const slot = k + 2;
    const at = k * OVL.size;
    items.setUint32(at + OVL.nodeId, slot, true);
    items.setFloat32(at + OVL.x, k * 20, true);
    items.setFloat32(at + OVL.y, k * 20, true);
    items.setFloat32(at + OVL.width, 80, true);
    items.setFloat32(at + OVL.height, 80, true);
    items.setUint16(at + OVL.flags, k === 0 ? MODAL : LD, true);
    tl[slot] = HOISTED;
  }
  const slabs = {
    expectedSchema: SCHEMA,
    schemaHash: SCHEMA,
    frameId: Key64.ZERO,
    nodeCapacity: CAP,
    rows,
    rects,
    textSlab: new Uint8Array(0),
    childrenSlab: new DataView(new ArrayBuffer(0)),
    dirtyIndices: new DataView(new ArrayBuffer(0)),
    removedIds: new DataView(new ArrayBuffer(0)),
    overlays: items,
    facts: sceneFactEntries({ topLayerStates: tl, topmostModal: 2 }),
  };

  const scratch = new TopLayerTreeScratch();
  // Warm up once to grow scratch buffers.
  const first = new SceneReader(slabs, scratch);
  assert.equal(first.overlays.count, 4);
  const itemsBuf = scratch.items;
  const itemsView = scratch.itemsView;
  const idsBuf = scratch.ids;
  const parentsBuf = scratch.parents;

  const scratchCounts = measureCopies(() => {
    for (let i = 0; i < 256; i += 1) {
      const r = new SceneReader(slabs, scratch);
      assert.equal(r.overlays.nodeId(3), 5);
      assert.equal(r.overlays.pressOutcome(500, 500, 1).outcome, OverlayPress.lightDismiss);
    }
  });
  assert.equal(scratchCounts.abSlice, 0, 'reused TopLayerTreeScratch must never call ArrayBuffer.slice');
  assert.equal(scratchCounts.u8Slice, 0, 'reused TopLayerTreeScratch must never call Uint8Array.slice');
  assert.equal(scratch.items, itemsBuf);
  assert.equal(scratch.itemsView, itemsView);
  assert.equal(scratch.ids, idsBuf);
  assert.equal(scratch.parents, parentsBuf);

  const borrowCounts = measureCopies(() => {
    for (let i = 0; i < 256; i += 1) {
      const r = new SceneReader(slabs, null);
      assert.equal(r.overlays.nodeId(3), 5);
      assert.equal(r.overlays.pressOutcome(500, 500, 1).outcome, OverlayPress.lightDismiss);
    }
  });
  assert.equal(borrowCounts.abSlice, 0, 'borrowed OverlaySlab must never call ArrayBuffer.slice');
  assert.equal(borrowCounts.u8Slice, 0, 'borrowed OverlaySlab must never call Uint8Array.slice');
});

test('zero-copy guard (#25): EventBatchBuilder performs 0 TextEncoder.encode / slice calls across all builders', () => {
  const b = new EventBatchBuilder(32, 1024);
  const ts = new Key64(42, 1);
  const ext = {
    pressure: 1.5, // clamps to 1
    tangentialPressure: Number.NaN, // maps to 0
    tiltX: -120, // clamps to -90
    tiltY: 45,
    twist: 400, // clamps to 359
    width: 14,
    height: -2, // clamps to 0
  };
  const customPayload = Uint8Array.of(0xde, 0xad, 0xbe, 0xef);

  // Dirty arena first so we also prove coalesced_count (bytes 28..32) and inline keys are zeroed cleanly.
  b.pushCustom(1, 2, ts, 'dirty-sentinel', new Uint8Array(64).fill(0xaa));
  b.clear();

  const counts = measureCopies(() => {
    for (let round = 0; round < 64; round += 1) {
      b.clear();
      b.pushPress(1, 2, ts, 10, 20);
      b.pushContextMenu(1, 2, ts, 15, 25);
      b.pushFocus(1, 2, ts);
      b.pushBlur(1, 2, ts);
      b.pushPointer(1, 2, ts, NV_INTERACTION_EVENT.POINTER_DOWN, 1, 2, 7, 0, 1, 2, true);
      b.pushPointerRaw(1, ts, NV_INTERACTION_EVENT.POINTER_MOVE, 3, 4, 7, 0, 1, 2, ext);
      assert.equal(b.pushMagnifyRaw(1, ts, 5, 6, 1.25, NV_TRACKPAD_PHASE.CHANGED), true);
      assert.equal(b.pushRotateRaw(1, ts, 5, 6, 0.5, NV_TRACKPAD_PHASE.ENDED), true);
      b.pushKeyDown(1, 2, ts, 'Enter', 'Enter', 0, 13);
      b.pushKeyUp(1, 2, ts, '🚀', 'KeyR', 0, 82);
      b.pushKeyDown(1, 2, ts, 'VeryLongNonInlineKeyName_日本語', 'Unidentified', 0, 0);
      b.pushTableEventText(NV_TABLE_INTERACTION, 1, 2, ts, 0, 0, undefined, 'hello 🌍');
      b.pushWheel(1, 2, ts, 1, -2, 0);
      b.pushScroll(1, 2, ts, 0, 100, 400, 1200);
      b.pushScrollSnap(1, 2, ts, 0, 120, 400, 1200);
      b.pushScrollPrepare(1, 2, ts, 0, 80, 400, 800);
      b.pushLayout(1, 2, ts, 0, 0, 800, 600);
      b.pushResize(1, 2, ts, 800, 600);
      b.pushCustom(1, 2, ts, 'app:nav:✨', customPayload);
    }
  });
  assert.equal(counts.textEncode, 0, 'EventBatchBuilder must never call TextEncoder.encode');
  assert.equal(counts.abSlice, 0, 'EventBatchBuilder must never call ArrayBuffer.slice');
  assert.equal(counts.u8Slice, 0, 'EventBatchBuilder must never call Uint8Array.slice');

  const reader = b.toReader();
  assert.equal(reader.length, 19);
  const rawEv = reader.get(5);
  const decodedExt = rawEv.pointerExt();
  assert.ok(decodedExt !== null);
  assert.equal(decodedExt.pressure, 1);
  assert.equal(decodedExt.tangentialPressure, 0);
  assert.equal(decodedExt.tiltX, -90);
  assert.equal(decodedExt.tiltY, 45);
  assert.equal(decodedExt.twist, 359);
  assert.equal(decodedExt.width, 14);
  assert.equal(decodedExt.height, 0);
  // Bytes 28..32 (coalesced_count) must be zeroed even after reusing a dirty arena.
  const extBytes = rawEv.bytes();
  assert.equal(new DataView(extBytes.buffer, extBytes.byteOffset, 32).getUint32(28, true), 0);
  assert.equal(reader.get(8).key(), 'Enter');
  assert.equal(reader.get(8).code(), 'Enter');
  assert.equal(reader.get(9).key(), '🚀');
  assert.equal(reader.get(10).key(), 'VeryLongNonInlineKeyName_日本語');
  assert.equal(reader.get(10).code(), 'Unidentified');
  assert.equal(reader.get(11).text(), 'hello 🌍');
  assert.equal(reader.get(18).customName(), 'app:nav:✨');
  assert.deepEqual(Array.from(reader.get(18).customData()), [0xde, 0xad, 0xbe, 0xef]);
});

test('zero-copy guard (#25): WireWriter.putStr and WireReader.readBytes perform 0 temp allocations/copies', () => {
  const writer = new WireWriter(512);
  const payload = Uint8Array.of(1, 2, 3, 4, 5, 6, 7, 8);
  const strs = ['', 'ascii-key', 'café-élan', '日本語テスト🚀'];

  const counts = measureCopies(() => {
    for (let i = 0; i < 128; i += 1) {
      writer.clear();
      for (const s of strs) writer.putStr(s);
      for (const s of strs) writer.putBytes(s);
      writer.putBytes(payload);
      const view = writer.asView();
      const reader = new WireReader(view);
      for (const s of strs) assert.equal(reader.readStr(), s);
      for (const s of strs) assert.equal(reader.readStr(), s);
      const readBack = reader.readBytes();
      assert.equal(readBack.buffer, view.buffer, 'WireReader.readBytes must return a zero-copy subarray');
      assert.equal(readBack.byteLength, payload.byteLength);
      reader.requireEnd();
    }
    const optBuf = Uint8Array.of(1, 9, 8, 7);
    const decodedOpt = decodeOptRawBytes(optBuf);
    assert.ok(decodedOpt !== null);
    assert.equal(decodedOpt.buffer, optBuf.buffer, 'decodeOptRawBytes must return a zero-copy subarray');
    assert.equal(encodeOptRawStr(null), encodeOptRawBytes(null), 'null opt payloads share static singleton');
    const optStrBytes = encodeOptRawBytes('account:alice');
    assert.equal(optStrBytes[0], 1);
  });
  assert.equal(counts.textEncode, 0, 'WireWriter.putStr/putBytes/encodeOptRawBytes must never call TextEncoder.encode');
  assert.equal(counts.abSlice, 0, 'WireWriter/WireReader steady state must never call ArrayBuffer.slice');
  assert.equal(counts.u8Slice, 0, 'WireWriter/WireReader steady state must never call Uint8Array.slice');
});
