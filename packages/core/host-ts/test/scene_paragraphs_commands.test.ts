import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  Key64,
  sceneFactEntries,
  NVE_PARAGRAPH_NONE,
  NVE_PARAGRAPH_SPAN_LAYOUT,
  NVE_TEXT_RUN_LAYOUT,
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
  slabs,
} from './scene_fixture.ts';

test('multi-run paragraphs and ingress rejections', () => {
  const f = linearMemory();
  const owner2 = NODE_ID(2, 2);
  const paraText = new TextEncoder().encode('hé bold'); // 8 bytes
  const n2p = words([NVE_PARAGRAPH_NONE, NVE_PARAGRAPH_NONE, 0, NVE_PARAGRAPH_NONE]);
  const spanBuf = new ArrayBuffer(NVE_PARAGRAPH_SPAN_LAYOUT.size);
  const sp = new DataView(spanBuf);
  sp.setUint32(NVE_PARAGRAPH_SPAN_LAYOUT.ownerNodeId, owner2, true);
  sp.setUint32(NVE_PARAGRAPH_SPAN_LAYOUT.textOff, 0, true);
  sp.setUint32(NVE_PARAGRAPH_SPAN_LAYOUT.textLen, paraText.length, true);
  sp.setUint32(NVE_PARAGRAPH_SPAN_LAYOUT.runOff, 0, true);
  sp.setUint32(NVE_PARAGRAPH_SPAN_LAYOUT.runLen, 2, true);
  sp.setUint32(NVE_PARAGRAPH_SPAN_LAYOUT.maxLines, 4, true);

  const runsBuf = new ArrayBuffer(2 * NVE_TEXT_RUN_LAYOUT.size);
  const rd = new DataView(runsBuf);
  rd.setUint32(NVE_TEXT_RUN_LAYOUT.textOff, 0, true);
  rd.setUint32(NVE_TEXT_RUN_LAYOUT.textLen, 3, true);
  rd.setUint32(NVE_TEXT_RUN_LAYOUT.nodeId, owner2, true);
  rd.setFloat32(NVE_TEXT_RUN_LAYOUT.fontSize, 16, true);
  rd.setUint32(NVE_TEXT_RUN_LAYOUT.fontFamilyOff, 0, true);
  rd.setUint32(NVE_TEXT_RUN_LAYOUT.fontFamilyLen, 3, true); // "hé" from TEXT
  rd.setUint16(NVE_TEXT_RUN_LAYOUT.fontWeight, 400, true);

  const r1 = NVE_TEXT_RUN_LAYOUT.size;
  rd.setUint32(r1 + NVE_TEXT_RUN_LAYOUT.textOff, 3, true);
  rd.setUint32(r1 + NVE_TEXT_RUN_LAYOUT.textLen, 5, true);
  rd.setUint32(r1 + NVE_TEXT_RUN_LAYOUT.nodeId, owner2, true);
  rd.setUint32(r1 + NVE_TEXT_RUN_LAYOUT.color, 0xff0000ff, true);
  rd.setFloat32(r1 + NVE_TEXT_RUN_LAYOUT.fontSize, 20, true);
  rd.setUint16(r1 + NVE_TEXT_RUN_LAYOUT.fontWeight, 700, true);
  rd.setUint8(r1 + NVE_TEXT_RUN_LAYOUT.fontStyle, 1);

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
  assert.equal(runs.length, 2);
  assert.equal(s.runText(0, runs[0]!), 'hé');
  assert.equal(s.runFontFamily(runs[0]!), 'hé');
  assert.equal(s.runText(0, runs[1]!), ' bold');
  assert.equal(runs[1]!.fontWeight, 700);
  assert.equal(runs[1]!.fontSize, 20);

  // Wrong owner_node_id returns -1 from paragraphSlot.
  const wrongOwner = new DataView(spanBuf.slice(0));
  wrongOwner.setUint32(NVE_PARAGRAPH_SPAN_LAYOUT.ownerNodeId, NODE_ID(2, 9), true);
  assert.equal(new SceneReader(mkSlabs({ paragraphs: wrongOwner })).paragraphSlot(2), -1);

  // Malformed slabs rejected at construction.
  const badMap = new DataView(n2p.buffer.slice(0));
  badMap.setUint32(2 * 4, 1, true);
  expectScene('invalidParagraph', () => new SceneReader(mkSlabs({ nodeToParagraph: badMap })), 'oob mapping');

  const midUtf8 = new DataView(runsBuf.slice(0));
  midUtf8.setUint32(NVE_TEXT_RUN_LAYOUT.textLen, 2, true);
  midUtf8.setUint32(r1 + NVE_TEXT_RUN_LAYOUT.textOff, 2, true);
  midUtf8.setUint32(r1 + NVE_TEXT_RUN_LAYOUT.textLen, 6, true);
  expectScene('invalidParagraph', () => new SceneReader(mkSlabs({ paragraphRuns: midUtf8 })), 'mid-utf8 run');

  const gapped = new DataView(runsBuf.slice(0));
  gapped.setUint32(r1 + NVE_TEXT_RUN_LAYOUT.textOff, 4, true);
  gapped.setUint32(r1 + NVE_TEXT_RUN_LAYOUT.textLen, 4, true);
  expectScene('invalidParagraph', () => new SceneReader(mkSlabs({ paragraphRuns: gapped })), 'gapped run');

  const badFf = new DataView(runsBuf.slice(0));
  badFf.setUint32(NVE_TEXT_RUN_LAYOUT.fontFamilyOff, 2, true);
  badFf.setUint32(NVE_TEXT_RUN_LAYOUT.fontFamilyLen, 1, true);
  expectScene('invalidParagraph', () => new SceneReader(mkSlabs({ paragraphRuns: badFf })), 'mid-utf8 fontFamily');

  const emptyWithRuns = new DataView(spanBuf.slice(0));
  emptyWithRuns.setUint32(NVE_PARAGRAPH_SPAN_LAYOUT.textLen, 0, true);
  expectScene('invalidParagraph', () => new SceneReader(mkSlabs({ paragraphs: emptyWithRuns })), 'empty text with runs');
});

test('table commands and ingress rejections', () => {
  const key = Key64.of('nve.web_view');
  const payload = new TextEncoder().encode('https://nve.dev');
  const cmds = words([key.lo, key.hi, NODE_ID(2, 2), 1, 0, payload.length, key.lo, key.hi, NODE_ID(2, 2), 2, payload.length, 0]);
  const s = new SceneReader(slabs({ commands: cmds, commandBytes: payload }));
  assert.equal(s.commands.count, 2);
  assert.ok(s.commands.at(0).tableKey.equals(key));
  assert.equal(s.commands.at(0).op, 1);
  assert.equal(new TextDecoder().decode(s.commands.payload(0)), 'https://nve.dev');
  assert.equal(s.commands.payload(1).length, 0);
  assert.throws(() => s.commands.at(2), RangeError);
  assert.throws(() => s.commands.payload(-1), RangeError);

  const oob = words([key.lo, key.hi, NODE_ID(2, 2), 1, payload.length, 1]);
  expectScene('invalidCommand', () => new SceneReader(slabs({ commands: oob, commandBytes: payload })), 'oob payload');
  const wrap = words([key.lo, key.hi, NODE_ID(2, 2), 1, 0xffff_ffff, 2]);
  expectScene('invalidCommand', () => new SceneReader(slabs({ commands: wrap, commandBytes: payload })), 'u32 wrap payload');
  expectScene('missingSlab', () => new SceneReader(slabs({ commands: new DataView(new ArrayBuffer(20)) })), 'ragged commands slab');
});
