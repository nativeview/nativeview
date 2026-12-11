import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  Key64,
  sceneFactEntries,
  NV_PARAGRAPH_NONE,
  NV_PARAGRAPH_SPAN_LAYOUT,
  NV_TEXT_RUN_LAYOUT,
  SceneReader,
  SceneValidationCache,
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

function buildFixture() {
  const f = linearMemory();
  const owner2 = NODE_ID(2, 2);
  const paraText = new TextEncoder().encode('hé ok');
  const n2p = words([NV_PARAGRAPH_NONE, NV_PARAGRAPH_NONE, 0, NV_PARAGRAPH_NONE]);

  const spanBuf = new ArrayBuffer(NV_PARAGRAPH_SPAN_LAYOUT.size);
  const sp = new DataView(spanBuf);
  sp.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.ownerNodeId, owner2, true);
  sp.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.textOff, 0, true);
  sp.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.textLen, paraText.length, true);
  sp.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.runOff, 0, true);
  sp.setUint32(NV_PARAGRAPH_SPAN_LAYOUT.runLen, 1, true);

  const runsBuf = new ArrayBuffer(NV_TEXT_RUN_LAYOUT.size);
  const rd = new DataView(runsBuf);
  rd.setUint32(NV_TEXT_RUN_LAYOUT.textOff, 0, true);
  rd.setUint32(NV_TEXT_RUN_LAYOUT.textLen, paraText.length, true);
  rd.setUint32(NV_TEXT_RUN_LAYOUT.nodeId, owner2, true);
  rd.setFloat32(NV_TEXT_RUN_LAYOUT.fontSize, 14, true);
  rd.setUint16(NV_TEXT_RUN_LAYOUT.fontWeight, 400, true);

  const rows = new DataView(f.memory, f.at.rows!, CAP * NODE_ROW_BYTES);
  const rects = new DataView(f.memory, f.at.rects!, CAP * LAYOUT_RECT_BYTES);
  const textSlab = new Uint8Array(f.memory, f.at.text!, TEXT.length);
  const childrenSlab = new DataView(f.memory, f.at.children!, 8);
  const dirtyIndices = new DataView(f.memory, f.at.dirty!, 8);
  const removedIds = new DataView(f.memory, f.at.removed!, 4);
  const nodeToParagraph = new DataView(n2p.buffer);
  const paragraphs = new DataView(spanBuf);
  const paragraphRuns = new DataView(runsBuf);
  const facts = sceneFactEntries({ topLayerStates: new Uint8Array(CAP), boxKinds: new Uint8Array(CAP) });

  const mkSlabs = (over: Partial<SceneSlabs> = {}): SceneSlabs => ({
    expectedSchema: SCHEMA,
    schemaHash: SCHEMA,
    frameId: new Key64(1, 0),
    sceneEpoch: 1,
    textSlabEpoch: new Key64(10, 0),
    paragraphEpoch: new Key64(20, 0),
    nodeCapacity: CAP,
    rows,
    rects,
    textSlab,
    childrenSlab,
    dirtyIndices,
    removedIds,
    facts,
    nodeToParagraph,
    paragraphs,
    paragraphRuns,
    paragraphText: paraText,
    ...over,
  });

  return { f, mkSlabs, textSlab, paraText };
}

test('SceneValidationCache: steady-state hit and invalidation on every key dimension', () => {
  const { mkSlabs, textSlab, paraText } = buildFixture();
  const cache = new SceneValidationCache();
  const open = (over: Partial<SceneSlabs> = {}) => new SceneReader(mkSlabs(over), undefined, cache);

  // 1. Cold miss.
  open();
  assert.equal(cache.valid, true);
  assert.equal(cache.lastTextSlabCached, false);
  assert.equal(cache.lastParagraphCached, false);

  // 2. Steady-state hit.
  open();
  assert.equal(cache.lastTextSlabCached, true);
  assert.equal(cache.lastParagraphCached, true);

  // 3. Text buffer identity change invalidates both text and paragraph.
  const textCopy = textSlab.slice();
  open({ textSlab: textCopy });
  assert.equal(cache.lastTextSlabCached, false);
  assert.equal(cache.lastParagraphCached, false);
  open({ textSlab: textCopy });
  assert.equal(cache.lastTextSlabCached, true);
  assert.equal(cache.lastParagraphCached, true);

  // 4. Paragraph buffer identity change keeps text cached, re-validates paragraph.
  const paraCopy = paraText.slice();
  open({ textSlab: textCopy, paragraphText: paraCopy });
  assert.equal(cache.lastTextSlabCached, true);
  assert.equal(cache.lastParagraphCached, false);

  // 5. Text slab length change invalidates both.
  open();
  open();
  open({ textSlab: textSlab.subarray(0, 3) });
  assert.equal(cache.lastTextSlabCached, false);
  assert.equal(cache.lastParagraphCached, false);

  // 6. textSlabEpoch bump invalidates BOTH text and paragraph.
  open();
  open();
  assert.equal(cache.lastTextSlabCached, true);
  assert.equal(cache.lastParagraphCached, true);
  open({ textSlabEpoch: new Key64(11, 0) });
  assert.equal(cache.lastTextSlabCached, false);
  assert.equal(cache.lastParagraphCached, false);

  // 7. paragraphEpoch bump keeps text cached, re-validates paragraph.
  open({ textSlabEpoch: new Key64(11, 0) });
  assert.equal(cache.lastTextSlabCached, true);
  assert.equal(cache.lastParagraphCached, true);
  open({ textSlabEpoch: new Key64(11, 0), paragraphEpoch: new Key64(21, 0) });
  assert.equal(cache.lastTextSlabCached, true);
  assert.equal(cache.lastParagraphCached, false);

  // 8. nodeCapacity change invalidates paragraph while keeping text cached.
  open({ textSlabEpoch: new Key64(11, 0), paragraphEpoch: new Key64(21, 0) });
  assert.equal(cache.lastTextSlabCached, true);
  assert.equal(cache.lastParagraphCached, true);
  const cap3 = 3;
  open({
    textSlabEpoch: new Key64(11, 0),
    paragraphEpoch: new Key64(21, 0),
    nodeCapacity: cap3,
    dirtyIndices: new DataView(words([1, 2]).buffer),
    facts: sceneFactEntries({ topLayerStates: new Uint8Array(cap3), boxKinds: new Uint8Array(cap3) }),
  });
  assert.equal(cache.lastTextSlabCached, true);
  assert.equal(cache.lastParagraphCached, false);

  // 9. sceneEpoch change invalidates both.
  open();
  open();
  open({ sceneEpoch: 2 });
  assert.equal(cache.lastTextSlabCached, false);
  assert.equal(cache.lastParagraphCached, false);
});

test('SceneValidationCache: hostile epoch=0 UTF-8 rejected and failed frame resets cache', () => {
  const { mkSlabs } = buildFixture();
  const cache = new SceneValidationCache();
  const open = (over: Partial<SceneSlabs> = {}) => new SceneReader(mkSlabs(over), undefined, cache);

  // Hostile invalid UTF-8 with epoch == 0 is rejected and never cached.
  expectScene(
    'invalidUtf8',
    () =>
      open({
        textSlabEpoch: Key64.ZERO,
        paragraphEpoch: Key64.ZERO,
        textSlab: new Uint8Array([0xff, 0xfe, 0x80]),
      }),
    'hostile epoch=0 invalid utf8',
  );
  assert.equal(cache.valid, false);
  assert.equal(cache.lastTextSlabCached, false);
  assert.equal(cache.lastParagraphCached, false);

  // Warm cache on valid frame.
  open();
  open();
  assert.equal(cache.valid, true);
  assert.equal(cache.lastTextSlabCached, true);
  assert.equal(cache.lastParagraphCached, true);

  // Rejected frame resets cache so subsequent frame with prior cached key re-validates.
  expectScene('schemaMismatch', () => open({ schemaHash: new Key64(1, 0) }), 'bad schema');
  assert.equal(cache.valid, false);

  open();
  assert.equal(cache.valid, true);
  assert.equal(cache.lastTextSlabCached, false);
  assert.equal(cache.lastParagraphCached, false);
});
