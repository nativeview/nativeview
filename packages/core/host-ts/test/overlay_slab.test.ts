import assert from 'node:assert/strict';
import { test } from 'node:test';

import { CLOSE_KEY_VECTORS, TOP_LAYER_PRESS_VECTORS, TOP_LAYER_TREES } from './top_layer_vectors.generated.ts';
import {
  Key64,
  NVE_LAYOUT_RECT_LAYOUT as RECT,
  NVE_NODE_ROW_FLAG_LIVE,
  NVE_NODE_ROW_LAYOUT as ROW,
  NVE_OVERLAY_FLAG_CLOSE_ON_ESCAPE as COE,
  NVE_OVERLAY_FLAG_LIGHT_DISMISS as LD,
  NVE_OVERLAY_FLAG_MODAL as MODAL,
  NVE_OVERLAY_ITEM_LAYOUT as OVL,
  NVE_SCROLL_OFFSET_LAYOUT as SCROLL,
  NVE_TOP_LAYER_STATE_HIDDEN as HIDDEN,
  NVE_TOP_LAYER_STATE_HOISTED as HOISTED,
  NVE_TOP_LAYER_STATE_NONE as NONE,
  OverlayPress,
  SceneError,
  isCloseRequestKey,
  topLayerPress,
  SceneReader,
  TopLayerTreeScratch,
  sceneFactEntries,
} from '../src/index.ts';

const SCHEMA = new Key64(0x54181c0e, 0x9ca6e2d1);
const CAP = 9;

// Slots (generation 0): 1 root, 2 anchor button, 3 popover P, 4 modal M, 5 popover N nested in M,
// 6 manual toast T, 7 scroll container (scrolled y = 50), 8 anchor inside the scroller.
const P = 3;
const M = 4;
const N = 5;
const T = 6;

/** One overlay of a case: slot, flags, box, anchor slot. */
type Ov = readonly [slot: number, flags: number, x: number, y: number, w: number, h: number, anchor: number];

const POP: Ov = [P, LD, 10, 40, 100, 100, 2];
const MOD: Ov = [M, MODAL | COE, 100, 100, 200, 200, 0];
const NESTED: Ov = [N, LD, 150, 150, 20, 20, 0];
const TOAST: Ov = [T, 0, 350, 0, 50, 50, 0];

/** The overlay slab bytes of the last `open` (the frame memory a host would see reused). */
let lastItems = new DataView(new ArrayBuffer(0));

/** The same scene as the Java `OverlaySlabTest` and the Dart `overlay_slab_suite`. */
function open(ovs: readonly Ov[], states?: Uint8Array, treeScratch?: TopLayerTreeScratch): SceneReader {
  const rows = new DataView(new ArrayBuffer(CAP * ROW.size));
  const rects = new DataView(new ArrayBuffer(CAP * RECT.size));
  const node = (i: number, parent: number, x: number, y: number, w: number, h: number): void => {
    rows.setUint32(i * ROW.size + ROW.parent, parent, true);
    rows.setUint8(i * ROW.size + ROW.primarySlot, 0xff);
    rows.setUint8(i * ROW.size + ROW.flags, NVE_NODE_ROW_FLAG_LIVE);
    [x, y, w, h].forEach((v, k) => rects.setFloat32(i * RECT.size + 4 * k, v, true));
  };
  node(1, 0, 0, 0, 400, 400);
  node(2, 1, 10, 10, 50, 20);
  node(3, 1, 0, 0, 100, 100);
  node(4, 1, 0, 0, 200, 200);
  node(5, 4, 50, 50, 20, 20);
  node(6, 1, 0, 0, 50, 50);
  node(7, 1, 0, 300, 100, 100);
  node(8, 7, 0, 320, 10, 10);
  const scroll = new DataView(new ArrayBuffer(SCROLL.size));
  scroll.setUint32(SCROLL.nodeId, 7, true);
  scroll.setFloat32(SCROLL.y, 50, true);
  const items = new DataView(new ArrayBuffer(ovs.length * OVL.size));
  const tl = states ?? new Uint8Array(CAP);
  ovs.forEach(([slot, flags, x, y, w, h, anchor], k) => {
    const at = k * OVL.size;
    items.setUint32(at + OVL.nodeId, slot, true);
    [x, y, w, h].forEach((v, j) => items.setFloat32(at + OVL.x + 4 * j, v, true));
    items.setUint16(at + OVL.flags, flags, true);
    items.setUint32(at + OVL.backdropColor, 0x8c2a170f, true);
    items.setUint32(at + OVL.anchorNodeId, anchor, true);
    if (states === undefined) tl[slot] = HOISTED;
  });
  lastItems = items;
  return new SceneReader({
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
    scrollOffsets: scroll,
    overlays: items,
    // The runtime publishes the topmost MODAL-flagged overlay as the `topmost_modal` fact.
    facts: sceneFactEntries({ topLayerStates: tl, topmostModal: ovs.findLast((o) => (o[1] & MODAL) !== 0)?.[0] ?? 0 }),
  }, treeScratch);
}

test('a reused tree scratch is captured into, never reallocated, frame after frame', () => {
  const scratch = new TopLayerTreeScratch();
  assert.ok(open([MOD, NESTED], undefined, scratch).overlays.isWithin(N, M));
  const ids = scratch.ids;
  assert.equal(ids.length, CAP, 'grown once to the frame capacity');
  const next = open([POP], undefined, scratch).overlays;
  assert.equal(scratch.ids, ids, 'the next frame reuses the same buffers');
  assert.ok(next.isWithin(N, M) && !next.isWithin(M, N), 'the capture is the new frame');
  assert.equal(open([], undefined, scratch).overlays.isWithin(N, M), false, 'no overlay open: nothing captured');
  assert.equal(scratch.ids, ids);
});

test('every generated conformance vector matches the Rust reference', () => {
  assert.ok(TOP_LAYER_PRESS_VECTORS.length >= 40);
  for (const v of TOP_LAYER_PRESS_VECTORS) {
    const items = new DataView(new ArrayBuffer(v.overlays.length * OVL.size));
    v.overlays.forEach((o, k) => {
      const at = k * OVL.size;
      items.setUint32(at + OVL.nodeId, o.node, true);
      items.setFloat32(at + OVL.x, o.x, true);
      items.setFloat32(at + OVL.y, o.y, true);
      items.setFloat32(at + OVL.width, o.width, true);
      items.setFloat32(at + OVL.height, o.height, true);
      items.setUint16(at + OVL.flags, o.flags, true);
      items.setUint8(at + OVL.layer, o.layer);
      items.setUint32(at + OVL.backdropColor, o.color, true);
      items.setUint32(at + OVL.anchorNodeId, o.anchor, true);
    });
    const parents = TOP_LAYER_TREES[v.tree]!;
    const tree = {
      isWithin(node: number, ancestor: number): boolean {
        for (let cur = node, hops = 0; cur !== 0 && hops <= parents.size; hops++, cur = parents.get(cur) ?? 0) {
          if (cur === ancestor) return true;
        }
        return false;
      },
    };
    const dismissed: number[] = [];
    const got = topLayerPress(items, v.topmostModal, v.x, v.y, v.hit, tree, (id) => dismissed.push(id));
    assert.deepEqual(got, { outcome: v.outcome, target: v.until, modalBarrier: v.modalBarrier }, v.name);
    assert.deepEqual(dismissed, v.dismissed, v.name);
  }
  for (const [key, isClose] of CLOSE_KEY_VECTORS) assert.equal(isCloseRequestKey(key), isClose, `close key '${key}'`);
});

test('find', () => {
  const o = open([POP, MOD, TOAST]).overlays;
  assert.equal(o.find(T), 2);
  assert.equal(o.find(0), -1);
});

test('the items and tree are a snapshot that survives the frame memory being reused', () => {
  const s = open([MOD, NESTED]);
  const o = s.overlays;
  new Uint8Array(lastItems.buffer).fill(0xff);
  assert.equal(o.nodeId(0), M, 'items were copied');
  assert.ok(o.isWithin(N, M) && o.isWithin(M, M) && !o.isWithin(M, N) && !o.isWithin(2, M), 'captured tree');
  assert.ok(!o.isWithin(N | (1 << 24), M) && !o.isWithin(99, 1), 'stale or out of range');
  const dismissed: number[] = [];
  assert.deepEqual(o.pressOutcome(5, 5, 2, (id) => dismissed.push(id)), { outcome: OverlayPress.lightDismiss, target: N, modalBarrier: true });
  assert.deepEqual(dismissed, [N], 'the popover above the modal closes, the modal blocks');
  assert.equal(o.pressOutcome(155, 155, N).outcome, OverlayPress.inside, 'hit by tree');
  assert.equal(open([TOAST]).overlays.pressOutcome(5, 5, 0).outcome, OverlayPress.none);
});

test('top-layer states and validation', () => {
  const states = new Uint8Array(CAP);
  states[M] = HOISTED;
  states[P] = HIDDEN;
  const o = open([[M, MODAL, 0, 0, 1, 1, 0]], states).overlays;
  assert.equal(o.topLayerState(M), HOISTED);
  assert.equal(o.topLayerState(P), HIDDEN);
  assert.equal(o.topLayerState(2), NONE);
  assert.equal(o.topLayerState(M | (1 << 24)), NONE, 'stale generation');
  assert.throws(() => open([POP, [P, 0, 0, 0, 1, 1, 0]]), (e: unknown) => e instanceof SceneError && e.kind === 'invalidOverlay', 'duplicate overlay node');
});
