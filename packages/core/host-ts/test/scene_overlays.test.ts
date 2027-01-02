import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  CLOSE_REQUEST_KEYS,
  isCloseRequestKey,
  Key64,
  sceneFactEntries,
  NV_OVERLAY_FLAG_CLOSE_ON_ESCAPE,
  NV_OVERLAY_FLAG_MASK,
  NV_OVERLAY_ITEM_LAYOUT,
  NV_OVERLAY_LAYER_MAX,
  NV_TOP_LAYER_STATE_HIDDEN as HIDDEN,
  NV_TOP_LAYER_STATE_HOISTED as HOISTED,
  NV_TOP_LAYER_STATE_NONE as NONE,
  SceneReader,
} from '../src/index.ts';
import * as host from '../src/index.ts';
import type { SceneSlabs } from '../src/index.ts';
import {
  SCHEMA,
  TEXT,
  NODE_ROW_BYTES,
  LAYOUT_RECT_BYTES,
  CAP,
  NODE_ID,
  linearMemory,
  expectScene,
} from './scene_fixture.ts';

test('top-layer overlays and ingress rejections', () => {
  const STATES = Uint8Array.of(NONE, NONE, HOISTED, HIDDEN);
  const f = linearMemory();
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
    // Slot 2 hoisted (the open overlay), slot 3 hidden (a closed overlay root).
    facts: sceneFactEntries({ topLayerStates: STATES, boxKinds: new Uint8Array(CAP) }),
    ...over,
  });
  const mkOverlay = (nid: number, x: number, y: number, w: number, h: number, flags: number, layer: number, pad = 0, anchor = 0): DataView => {
    const d = new DataView(new ArrayBuffer(NV_OVERLAY_ITEM_LAYOUT.size));
    d.setUint32(0, nid, true);
    d.setFloat32(4, x, true);
    d.setFloat32(8, y, true);
    d.setFloat32(12, w, true);
    d.setFloat32(16, h, true);
    d.setUint16(20, flags, true);
    d.setUint8(22, layer);
    d.setUint8(23, pad);
    d.setUint32(NV_OVERLAY_ITEM_LAYOUT.backdropColor, 0xc8030201, true);
    d.setUint32(NV_OVERLAY_ITEM_LAYOUT.anchorNodeId, anchor, true);
    return d;
  };
  const s = new SceneReader(mkSlabs({ overlays: mkOverlay(NODE_ID(2, 2), 40, 50, 200, 120, 3 | NV_OVERLAY_FLAG_CLOSE_ON_ESCAPE, 2, 0, NODE_ID(3, 1)) }));
  const ov = s.overlays;
  assert.equal(ov.anchorNodeId(0), NODE_ID(3, 1));
  expectScene('invalidOverlay', () => new SceneReader(mkSlabs({ overlays: mkOverlay(NODE_ID(2, 2), 0, 0, 10, 10, 0, 1, 0, NODE_ID(3, 7)) })), 'stale anchor');
  expectScene('invalidOverlay', () => new SceneReader(mkSlabs({ overlays: mkOverlay(NODE_ID(2, 2), 0, 0, 10, 10, 0, 1, 0, NODE_ID(99, 0)) })), 'anchor out of range');
  assert.equal(ov.count, 1);
  assert.equal(ov.nodeId(0), NODE_ID(2, 2));
  assert.equal(ov.x(0), 40);
  assert.equal(ov.y(0), 50);
  assert.equal(ov.width(0), 200);
  assert.equal(ov.height(0), 120);
  assert.equal(ov.layer(0), 2);
  assert.ok(ov.isModal(0) && ov.hasBackdropScrim(0) && !ov.lightDismiss(0) && (ov.flags(0) & NV_OVERLAY_FLAG_CLOSE_ON_ESCAPE) !== 0);
  assert.equal(ov.backdropColor(0), 0xc8030201, 'backdrop color roundtrips unsigned');
  assert.equal(ov.topLayerState(NODE_ID(2, 2)), HOISTED);
  assert.equal(ov.topLayerState(NODE_ID(3, 1)), HIDDEN);
  assert.equal(ov.topLayerState(NODE_ID(1, 1)), NONE);
  assert.equal(ov.topLayerState(NODE_ID(2, 9)), NONE, 'stale generation');
  assert.equal(ov.topLayerState(NODE_ID(99, 0)), NONE, 'out of range');
  // Scene facts: read back, then every table / element / cross-fact violation.
  const open = mkOverlay(NODE_ID(2, 2), 0, 0, 10, 10, 1, 1);
  const withFacts = (facts: Omit<Parameters<typeof sceneFactEntries>[0], "boxKinds"> & { boxKinds?: Uint8Array }) => mkSlabs({ overlays: open, facts: sceneFactEntries({ boxKinds: new Uint8Array(CAP), ...facts }) });
  const factScene = new SceneReader(withFacts({ topLayerStates: STATES, closeTarget: NODE_ID(2, 2), topmostModal: NODE_ID(2, 2) }));
  assert.deepEqual([factScene.facts.closeTarget, factScene.facts.topmostModal], [NODE_ID(2, 2), NODE_ID(2, 2)]);
  assert.equal(s.facts.closeTarget, 0, 'no close target by default');
  expectScene('invalidSceneFact', () => new SceneReader(withFacts({ topLayerStates: STATES.subarray(0, CAP - 1) })), 'short topLayerStates');
  expectScene('invalidSceneFact', () => new SceneReader(withFacts({ topLayerStates: Uint8Array.of(0, HIDDEN + 1, HOISTED, 0) })), 'state out of range');
  const boxKinds = Object.entries(host).flatMap(([name, kind]) => (name.startsWith('NV_BOX_KIND_') ? [Number(kind)] : []));
  assert.ok(boxKinds.length > 1, 'the generated box kinds');
  for (const kind of boxKinds) {
    const scene = new SceneReader(withFacts({ topLayerStates: STATES, boxKinds: new Uint8Array(CAP).fill(kind) }));
    assert.equal(scene.facts.boxKinds[1], kind);
  }
  const invalidKind = new Uint8Array(CAP).fill(Math.max(...boxKinds) + 1, CAP - 1);
  expectScene('invalidSceneFact', () => new SceneReader(withFacts({ topLayerStates: STATES, boxKinds: invalidKind })), 'box kind out of range');
  expectScene('invalidSceneFact', () => new SceneReader(withFacts({ topLayerStates: STATES, closeTarget: NODE_ID(2, 9) })), 'stale close target');
  expectScene('invalidSceneFact', () => new SceneReader(withFacts({ topLayerStates: STATES, topmostModal: NODE_ID(99, 0) })), 'modal out of range');
  expectScene('invalidTopLayerState', () => new SceneReader(withFacts({ topLayerStates: STATES, topmostModal: NODE_ID(3, 1) })), 'hidden modal');
  const good = sceneFactEntries({ topLayerStates: STATES, boxKinds: new Uint8Array(CAP) });
  expectScene('invalidSceneFact', () => new SceneReader(mkSlabs({ overlays: open, facts: good.slice(1) })), 'missing fact');
  expectScene('invalidSceneFact', () => new SceneReader(mkSlabs({ overlays: open, facts: [...good, good[1]!] })), 'duplicate fact');
  expectScene('invalidSceneFact', () => new SceneReader(mkSlabs({ overlays: open, facts: [...good, { ...good[1]!, idLo: good[1]!.idLo ^ 1 }] })), 'unknown fact');
  expectScene('invalidSceneFact', () => new SceneReader(mkSlabs({ overlays: open, facts: [good[0]!, { ...good[1]!, stride: 2 }, good[2]!, good[3]!] })), 'scalar stride');
  expectScene('invalidTopLayerState', () => new SceneReader(mkSlabs({
    overlays: mkOverlay(NODE_ID(2, 2), 0, 0, 10, 10, 0, 1),
    facts: sceneFactEntries({ topLayerStates: Uint8Array.of(NONE, NONE, HIDDEN, NONE), boxKinds: new Uint8Array(CAP) }),
  })), 'overlay not hoisted');
  expectScene('invalidOverlay', () => new SceneReader(mkSlabs({ overlays: mkOverlay(NODE_ID(2, 2), 0, 0, 10, 10, NV_OVERLAY_FLAG_MASK + 1, 1) })), 'unknown flag bit');
  expectScene('invalidOverlay', () => new SceneReader(mkSlabs({ overlays: mkOverlay(NODE_ID(2, 2), 0, 0, 10, 10, 0, NV_OVERLAY_LAYER_MAX + 1) })), 'layer past max');
  assert.equal(ov.find(NODE_ID(2, 2)), 0);
  assert.equal(ov.find(0xdead), -1);
  assert.throws(() => ov.nodeId(1), RangeError);

  expectScene('invalidOverlay', () => new SceneReader(mkSlabs({ overlays: mkOverlay(0, 0, 0, 10, 10, 0, 1) })), 'null node');
  expectScene('invalidOverlay', () => new SceneReader(mkSlabs({ overlays: mkOverlay(NODE_ID(2, 9), 0, 0, 10, 10, 0, 1) })), 'stale gen');
  expectScene('invalidOverlay', () => new SceneReader(mkSlabs({ overlays: mkOverlay(NODE_ID(2, 2), Number.NaN, 0, 10, 10, 0, 1) })), 'NaN x');
  expectScene('invalidOverlay', () => new SceneReader(mkSlabs({ overlays: mkOverlay(NODE_ID(2, 2), 0, 0, -1, 10, 0, 1) })), 'neg width');
  expectScene('invalidOverlay', () => new SceneReader(mkSlabs({ overlays: mkOverlay(NODE_ID(2, 2), 0, 0, 10, 10, 0, NV_OVERLAY_LAYER_MAX + 1) })), 'bad layer');
  expectScene('invalidOverlay', () => new SceneReader(mkSlabs({ overlays: mkOverlay(NODE_ID(2, 2), 0, 0, 10, 10, 0x80, 1) })), 'bad flags');
  expectScene('invalidOverlay', () => new SceneReader(mkSlabs({ overlays: mkOverlay(NODE_ID(2, 2), 0, 0, 10, 10, 0, 1, 12) })), 'placement past max');
  expectScene('missingSlab', () => new SceneReader(mkSlabs({ overlays: new DataView(new ArrayBuffer(20)) })), 'ragged overlays slab');
});

test('close-request keys are the one generated list: Escape and GoBack, exact, no legacy Esc', () => {
  assert.deepEqual([...CLOSE_REQUEST_KEYS], ['Escape', 'GoBack']);
  assert.ok(Object.isFrozen(CLOSE_REQUEST_KEYS));
  for (const k of ['Escape', 'GoBack']) assert.ok(isCloseRequestKey(k), k);
  for (const k of ['Esc', 'escape', 'Back', '']) assert.ok(!isCloseRequestKey(k), k);
});
