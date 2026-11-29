import assert from 'node:assert/strict';
import { test } from 'node:test';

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
  SceneReader,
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
const MOD_LD: Ov = [M, MODAL | LD, 100, 100, 200, 200, 0];
const NESTED: Ov = [N, LD, 150, 150, 20, 20, 0];
const TOAST: Ov = [T, 0, 350, 0, 50, 50, 0];
const SCROLLED_ANCHOR: Ov = [P, LD, 200, 0, 50, 50, 8];

/** The overlay slab bytes of the last `open` (the frame memory a host would see reused). */
let lastItems = new DataView(new ArrayBuffer(0));

/** The same scene as the Java `OverlaySlabTest` and the Dart `overlay_slab_suite`. */
function open(ovs: readonly Ov[], states?: Uint8Array): SceneReader {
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
    facts: sceneFactEntries({ topLayerStates: tl }),
  });
}

test('pressOutcome matches the Skia shell reference', () => {
  const cases: [string, Ov[], number, number, number, OverlayPress, number][] = [
    ['no overlays', [], 5, 5, 0, OverlayPress.none, 0],
    ['inside the popover box', [POP], 20, 50, 0, OverlayPress.inside, P],
    ['outside closes the popover', [POP], 300, 380, 0, OverlayPress.lightDismiss, P],
    ['the anchor never light-dismisses', [POP], 20, 15, 0, OverlayPress.none, 0],
    ['hit in the subtree beyond the box', [POP], 300, 380, P, OverlayPress.inside, P],
    ['modal blocks without light dismiss', [MOD], 5, 5, 0, OverlayPress.blockedByModal, M],
    ['light-dismiss modal closes', [MOD_LD], 5, 5, 0, OverlayPress.lightDismiss, M],
    ['inside the modal', [MOD], 150, 120, M, OverlayPress.inside, M],
    ['modal body closes its nested popover', [MOD, NESTED], 120, 120, M, OverlayPress.lightDismiss, N],
    ['nested popover hit', [MOD, NESTED], 155, 155, N, OverlayPress.inside, N],
    ['a nested hit is inside the enclosing modal', [NESTED, MOD], 5, 5, N, OverlayPress.inside, M],
    ['manual toast is skipped', [POP, TOAST], 300, 380, 0, OverlayPress.lightDismiss, P],
    ['inside the manual toast', [POP, TOAST], 360, 10, T, OverlayPress.inside, T],
    ['popover above the modal closes first', [MOD, POP], 5, 390, 0, OverlayPress.lightDismiss, P],
    ['scrolled anchor at its viewport box', [SCROLLED_ANCHOR], 5, 275, 0, OverlayPress.none, 0],
    ["scrolled anchor's unscrolled box closes", [SCROLLED_ANCHOR], 5, 325, 0, OverlayPress.lightDismiss, P],
  ];
  for (const [name, ovs, x, y, hit, outcome, target] of cases) {
    const o = open(ovs).overlays;
    assert.equal(o.pressOutcome(x, y, hit), outcome, name);
    assert.equal(o.pressTarget, target, `${name} target`);
  }
});

test('close-request target, topmost modal, find, and top-layer roots', () => {
  const close: [string, Ov[], number][] = [
    ['none open', [], 0],
    ['light dismiss alone takes no close request', [POP], 0],
    ['close-on-escape popover', [[P, LD | COE, 0, 0, 1, 1, 0]], P],
    ['front close-on-escape wins', [[M, MODAL, 0, 0, 1, 1, 0], [P, COE, 0, 0, 1, 1, 0]], P],
    ['a non-escapable modal owns and blocks', [[P, COE, 0, 0, 1, 1, 0], [M, MODAL, 0, 0, 1, 1, 0]], 0],
    ['escapable modal', [MOD], M],
  ];
  for (const [name, ovs, want] of close) assert.equal(open(ovs).overlays.topmostCloseRequestTarget(), want, name);
  const o = open([POP, MOD, TOAST]).overlays;
  assert.equal(o.topmostModal(), 1);
  assert.equal(open([POP, TOAST]).overlays.topmostModal(), -1);
  assert.equal(o.find(T), 2);
  assert.equal(o.find(0), -1);
  assert.equal(o.topLayerRootOf(5), M, "a nested node's root is the modal");
  assert.equal(open([POP]).overlays.topLayerRootOf(8), 0, 'not in the top layer');
});

test('the policy is a snapshot that survives the frame memory being reused', () => {
  const o = open([MOD]).overlays;
  new Uint8Array(lastItems.buffer).fill(0xff);
  assert.equal(o.nodeId(0), M, 'items were copied');
  assert.equal(o.pressOutcome(5, 5, 0), OverlayPress.blockedByModal);
  assert.equal(o.pressOutcome(150, 150, 0), OverlayPress.inside);
  assert.equal(o.topmostCloseRequestTarget(), M);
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
