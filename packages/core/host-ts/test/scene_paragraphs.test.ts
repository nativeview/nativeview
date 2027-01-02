import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  isTruncated,
  Key64,
  sceneFactEntries,
  NV_PARAGRAPH_NONE,
  NV_PARAGRAPH_SPAN_LAYOUT,
  NV_TEXT_RUN_LAYOUT,
  SceneReader,
} from '../src/index.ts';
import type { SceneSlabs } from '../src/index.ts';
import {
  SCHEMA,
  TEXT,
  words,
  NODE_ROW_BYTES,
  LAYOUT_RECT_BYTES,
  CAP,
  NODE_ID,
  linearMemory,
  expectScene,
} from './scene_fixture.ts';

test('multi-run paragraphs and ingress rejections', () => {
  const f = linearMemory();
  const owner2 = NODE_ID(2, 2);
  const paraText = new TextEncoder().encode('hé bold'); // 8 bytes
  const n2p = words([NV_PARAGRAPH_NONE, NV_PARAGRAPH_NONE, 0, NV_PARAGRAPH_NONE]);
  const spanBuf = new ArrayBuffer(NV_PARAGRAPH_SPAN_LAYOUT.size);
  const sp = new DataView(spanBuf);
  sp.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.ownerNodeId, owner2, true);
  sp.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.textOff, 0, true);
  sp.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.textLen, paraText.length, true);
  sp.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.runOff, 0, true);
  sp.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.runLen, 2, true);
  sp.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.maxLines, 4, true);
  sp.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.fullTextOff, 0, true);
  sp.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.fullTextLen, paraText.length, true);

  const runsBuf = new ArrayBuffer(2 * NV_TEXT_RUN_LAYOUT.size);
  const rd = new DataView(runsBuf);
  rd.setUint32(NV_TEXT_RUN_LAYOUT.textOff, 0, true);
  rd.setUint32(NV_TEXT_RUN_LAYOUT.textLen, 3, true);
  rd.setUint32(NV_TEXT_RUN_LAYOUT.nodeId, owner2, true);
  rd.setFloat32(NV_TEXT_RUN_LAYOUT.fontSize, 16, true);
  rd.setUint32(NV_TEXT_RUN_LAYOUT.fontFamily, 77, true);
  rd.setUint16(NV_TEXT_RUN_LAYOUT.fontWeight, 400, true);

  const r1 = NV_TEXT_RUN_LAYOUT.size;
  rd.setUint32(r1 + NV_TEXT_RUN_LAYOUT.textOff, 3, true);
  rd.setUint32(r1 + NV_TEXT_RUN_LAYOUT.textLen, 5, true);
  rd.setUint8(r1 + NV_TEXT_RUN_LAYOUT.textDecorationSet, 7);
  rd.setUint32(r1 + NV_TEXT_RUN_LAYOUT.textDecorationColor, 0xff0000ff, true);
  rd.setFloat32(r1 + NV_TEXT_RUN_LAYOUT.textDecorationThickness, 2.5, true);
  rd.setFloat32(r1 + NV_TEXT_RUN_LAYOUT.textUnderlineOffset, -1, true);
  rd.setUint32(r1 + NV_TEXT_RUN_LAYOUT.nodeId, owner2, true);
  rd.setUint32(r1 + NV_TEXT_RUN_LAYOUT.color, 0xff0000ff, true);
  rd.setFloat32(r1 + NV_TEXT_RUN_LAYOUT.fontSize, 20, true);
  rd.setUint16(r1 + NV_TEXT_RUN_LAYOUT.fontWeight, 700, true);
  rd.setUint8(r1 + NV_TEXT_RUN_LAYOUT.fontStyle, 1);

  const mkSlabs = (over: Partial<SceneSlabs> = {}): SceneSlabs => ({
    expectedSchema: SCHEMA,
    schemaHash: SCHEMA,
    frameId: Key64.ZERO,
    nodeCapacity: CAP,
    rows: new DataView(f.memory, f.at.rows!, CAP * NODE_ROW_BYTES),
    rects: new DataView(f.memory, f.at.rects!, CAP * LAYOUT_RECT_BYTES),
    textSlab: new Uint8Array(f.memory, f.at.text!, TEXT.length),
    childrenSlab: new DataView(f.memory, f.at.children!, 8),
    dirtyIndices: new DataView(f.memory, f.at.dirty!, 8),
    removedIds: new DataView(f.memory, f.at.removed!, 4),
    facts: sceneFactEntries({ topLayerStates: new Uint8Array(CAP), boxKinds: new Uint8Array(CAP) }),
    nodeToParagraph: new DataView(n2p.buffer.slice(0)),
    paragraphs: new DataView(spanBuf.slice(0)),
    paragraphRuns: new DataView(runsBuf.slice(0)),
    paragraphText: paraText.slice(),
    ...over,
  });

  const s = new SceneReader(mkSlabs());
  assert.equal(s.paragraphSlot(2), 0);
  assert.equal(s.paragraphSlot(1), -1);
  assert.equal(s.paragraphText(0), 'hé bold');
  assert.equal(s.paragraphSpan(0).maxLines, 4);
  const runs = s.paragraphRuns(0);
  const lines = runs.map((r) => [r.textDecorationColor, r.textDecorationThickness, r.textUnderlineOffset]);
  assert.deepEqual(lines, [
    [null, null, null],
    [0xff0000ff, 2.5, -1],
  ]);
  assert.equal(runs.length, 2);
  assert.equal(s.runText(0, runs[0]!), 'hé');
  assert.equal(runs[0]!.fontFamily, 77);
  assert.equal(runs[1]!.fontFamily, 0);
  assert.equal(s.runText(0, runs[1]!), ' bold');
  assert.equal(runs[1]!.fontWeight, 700);
  assert.equal(runs[1]!.fontSize, 20);
  assert.equal(s.paragraphFullText(0), 'hé bold');
  assert.equal(isTruncated(s.paragraphSpan(0)), false);

  // A `text-overflow` cut paints "hé" (run 0); the logical text stays "hé bold" in the same slab.
  const cutSpan = new DataView(spanBuf.slice(0));
  cutSpan.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.textLen, 3, true);
  cutSpan.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.runLen, 1, true);
  const cut = new SceneReader(mkSlabs({ paragraphs: cutSpan }));
  assert.equal(cut.paragraphText(0), 'hé');
  assert.equal(cut.paragraphFullText(0), 'hé bold');
  assert.equal(isTruncated(cut.paragraphSpan(0)), true);
  for (const [off, len] of [[0, 99], [0, 2], [2, 6]] as const) {
    const bad = new DataView(cutSpan.buffer.slice(0));
    bad.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.fullTextOff, off, true);
    bad.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.fullTextLen, len, true);
    expectScene('invalidParagraph', () => new SceneReader(mkSlabs({ paragraphs: bad })), `full text [${off}, +${len})`);
  }

  // Wrong owner_node_id returns -1 from paragraphSlot.
  const wrongOwner = new DataView(spanBuf.slice(0));
  wrongOwner.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.ownerNodeId, NODE_ID(2, 9), true);
  assert.equal(new SceneReader(mkSlabs({ paragraphs: wrongOwner })).paragraphSlot(2), -1);

  // Malformed slabs rejected at construction.
  const badMap = new DataView(n2p.buffer.slice(0));
  badMap.setUint32(2 * 4, 1, true);
  expectScene('invalidParagraph', () => new SceneReader(mkSlabs({ nodeToParagraph: badMap })), 'oob mapping');

  const midUtf8 = new DataView(runsBuf.slice(0));
  midUtf8.setUint32(NV_TEXT_RUN_LAYOUT.textLen, 2, true);
  midUtf8.setUint32(r1 + NV_TEXT_RUN_LAYOUT.textOff, 2, true);
  midUtf8.setUint32(r1 + NV_TEXT_RUN_LAYOUT.textLen, 6, true);
  expectScene('invalidParagraph', () => new SceneReader(mkSlabs({ paragraphRuns: midUtf8 })), 'mid-utf8 run');

  const gapped = new DataView(runsBuf.slice(0));
  gapped.setUint32(r1 + NV_TEXT_RUN_LAYOUT.textOff, 4, true);
  gapped.setUint32(r1 + NV_TEXT_RUN_LAYOUT.textLen, 4, true);
  expectScene('invalidParagraph', () => new SceneReader(mkSlabs({ paragraphRuns: gapped })), 'gapped run');

  const emptyWithRuns = new DataView(spanBuf.slice(0));
  emptyWithRuns.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.textLen, 0, true);
  expectScene('invalidParagraph', () => new SceneReader(mkSlabs({ paragraphs: emptyWithRuns })), 'empty text with runs');
});
