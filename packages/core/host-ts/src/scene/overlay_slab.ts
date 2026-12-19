/**
 * The frame's top-layer overlays (`NvSceneView::overlays`, back to front) and their
 * `top_layer_states` scene fact, validated once, plus the one overlay check that needs the host's
 * hit node: the pointer-press outcome ({@link topLayerPress}), the HTML "hide popovers until" rule
 * of the Rust reference `nativeview_layout::hide_popovers_until`, pinned by the generated conformance
 * vectors ([INV:top-layer-policy-conformance]). The topmost modal and the close-request target are
 * runtime scene facts (`SceneReader.facts`), never derived here. Items are read by index, never
 * decoded into objects.
 *
 * The items and, while an overlay is open, the scene tree's parent links are a snapshot (the links
 * in a grow-only {@link TopLayerTreeScratch} a host reuses for every frame): `pressOutcome` /
 * `isWithin` stay valid after the frame's linear memory is reused, until the next slab captured
 * into the same scratch.
 * `topLayerState` reads the frame and is valid only while it is.
 */
import {
  NV_OVERLAY_FLAG_BACKDROP_SCRIM,
  NV_OVERLAY_FLAG_LIGHT_DISMISS,
  NV_OVERLAY_FLAG_MASK,
  NV_OVERLAY_FLAG_MODAL,
  NV_OVERLAY_ITEM_LAYOUT,
  NV_OVERLAY_ITEM_SIZE,
  NV_OVERLAY_LAYER_MAX,
  NV_OVERLAY_PLACEMENT_MAX,
  NV_TOP_LAYER_STATE_HOISTED,
  NV_TOP_LAYER_STATE_NONE,
} from '../generated/nv_abi.generated.ts';
import { SceneError } from './slabs.ts';
import type { SceneReader } from './reader.ts';
import { isIntIn } from './table_reader.ts';

const OVL = NV_OVERLAY_ITEM_LAYOUT;

/** Outcome kind of {@link topLayerPress}. */
export const OverlayPress = {
  /** No open overlay reacts; the press reaches the scene. */
  none: 0,
  /** The press lands inside an open overlay or on an active anchor. */
  inside: 1,
  /** Send `close` to every dismissed overlay, one batch. */
  lightDismiss: 2,
  /** Outside a modal without light dismiss: the press is swallowed. */
  blockedByModal: 3,
} as const;
export type OverlayPress = (typeof OverlayPress)[keyof typeof OverlayPress];

/** The decision of {@link topLayerPress}. */
export interface TopLayerPress {
  readonly outcome: OverlayPress;
  /** `lightDismiss`: the backmost overlay closed; else `0`. */
  readonly target: number;
  /** The press must not reach anything below (a modal stopped it). */
  readonly modalBarrier: boolean;
}

/** Inclusive scene-tree containment: `node` is `ancestor` or lies within its subtree. */
export interface TopLayerTree {
  isWithin(node: number, ancestor: number): boolean;
}

/**
 * The "hide popovers until" outcome of a primary pointer DOWN at viewport `(x, y)` on hit node
 * `hit` (`0`: none; the deepest painted node) over the little-endian `NvOverlayItem`s of `items`
 * (back to front), with the `topmost_modal` fact `topmostModal` (`0`, or a node not open: none;
 * the MODAL flags are never read). Only
 * light-dismiss overlays and the topmost modal take part; a manual overlay never stops the walk
 * and never closes, but a press inside it lands in an open overlay (`inside` when nothing closes,
 * never blocked by the modal below it). The walk stops at the first overlay taking part that
 * contains the press (hit within it, or inside its box), at the first light-dismiss overlay whose
 * active anchor holds the hit (an anchor made inert by a modal is no anchor), and at the topmost
 * modal. `dismiss` receives every overlay to close, front to back.
 */
export function topLayerPress(
  items: DataView,
  topmostModal: number,
  x: number,
  y: number,
  hit: number,
  tree: TopLayerTree,
  dismiss: (nodeId: number) => void = () => {},
): TopLayerPress {
  return topLayerPressCount(items, items.byteLength / OVL.size, topmostModal, x, y, hit, tree, dismiss);
}

function topLayerPressCount(
  items: DataView,
  count: number,
  topmostModal: number,
  x: number,
  y: number,
  hit: number,
  tree: TopLayerTree,
  dismiss: (nodeId: number) => void = () => {},
): TopLayerPress {
  const node = (i: number): number => items.getUint32(i * OVL.size + OVL.nodeId, true);
  const flags = (i: number): number => items.getUint16(i * OVL.size + OVL.flags, true);
  const within = (n: number): boolean => hit !== 0 && n !== 0 && tree.isWithin(hit, n);
  let modal = count;
  for (let i = count - 1; topmostModal !== 0 && i >= 0; i--) {
    if (node(i) === topmostModal >>> 0) {
      modal = i;
      break;
    }
  }
  const hitActive = (): boolean => {
    for (let i = modal; i < count; i++) if (within(node(i))) return true;
    return modal === count;
  };
  let from = count;
  let barrier = false;
  let inside = false;
  for (let i = count - 1; i >= 0; i--) {
    const at = i * OVL.size;
    const light = (flags(i) & NV_OVERLAY_FLAG_LIGHT_DISMISS) !== 0;
    const w = items.getFloat32(at + OVL.width, true);
    const h = items.getFloat32(at + OVL.height, true);
    const rx = items.getFloat32(at + OVL.x, true);
    const ry = items.getFloat32(at + OVL.y, true);
    const contained = within(node(i)) || (w > 0 && h > 0 && x >= rx && y >= ry && x <= rx + w && y <= ry + h);
    if (i !== modal && !light) {
      inside ||= contained;
      continue;
    }
    if (contained) {
      inside = true;
      break;
    }
    if (i === modal) {
      barrier = !inside;
      if (light) from = i;
      break;
    }
    if (within(items.getUint32(at + OVL.anchorNodeId, true)) && hitActive()) {
      inside = true;
      break;
    }
    from = i;
  }
  if (from === count) {
    return { outcome: barrier ? OverlayPress.blockedByModal : inside ? OverlayPress.inside : OverlayPress.none, target: 0, modalBarrier: barrier };
  }
  for (let i = count - 1; i >= from; i--) {
    if ((flags(i) & NV_OVERLAY_FLAG_LIGHT_DISMISS) !== 0) dismiss(node(i));
  }
  return { outcome: OverlayPress.lightDismiss, target: node(from), modalBarrier: barrier };
}

/** Per-slot validation stamps shared by every slab: rejects duplicate ids in O(n) without clearing. */
let seen = new Uint32Array(0);
let stamp = 0;

const EMPTY_U32 = new Uint32Array(0);
const EMPTY_U8 = new Uint8Array(0);
const EMPTY_ITEMS_VIEW = new DataView(EMPTY_U8.buffer);

/**
 * Grow-only buffers for an {@link OverlaySlab}'s snapshot capture (overlay items plus live node id
 * and parent id per slot), reused across a host's frames: zero per-frame allocations (`ArrayBuffer`
 * / `DataView` / `Uint32Array`) while an overlay is open. A slab captured into it is valid until
 * the next slab captured into it.
 */
export class TopLayerTreeScratch {
  ids = EMPTY_U32;
  parents = EMPTY_U32;
  items = EMPTY_U8;
  itemsView = EMPTY_ITEMS_VIEW;
}

export class OverlaySlab implements TopLayerTree {
  readonly count: number;
  private readonly items: DataView;
  private readonly states: Uint8Array;
  /** Captured live node id per slot (`0`: dead) and its parent id, while an overlay is open. */
  private readonly treeIds: Uint32Array;
  private readonly treeParents: Uint32Array;
  /** Slots of the capture (the scratch may be longer, from a bigger earlier frame). */
  private readonly treeLen: number;
  /** True when `treeScratch === null` (borrowed view over live frame memory, zero copies). */
  private readonly borrowed: boolean;
  private readonly scene: SceneReader;
  /** The `topmost_modal` fact the press reads (`0`: none), captured with the items. */
  private readonly topmostModal: number;

  /**
   * Validates `items` against `scene`'s rows and its `top_layer_states` scene fact (`states`,
   * already validated by `resolveSceneFacts`); throws `SceneError` on the first invalid entry.
   *
   * - Passing a reused `TopLayerTreeScratch` captures `items` and the scene tree into grow-only
   *   buffers with zero steady-state allocations (valid after the frame buffer is reused).
   * - Omitting `treeScratch` allocates a fresh snapshot only when `count > 0`.
   * - Passing `null` borrows `items` and `scene` directly with zero copies and zero allocations
   *   (valid only while the frame's slabs stay live).
   */
  constructor(
    scene: SceneReader,
    items: DataView,
    states: Uint8Array,
    topmostModal: number,
    treeScratch?: TopLayerTreeScratch | null,
  ) {
    this.scene = scene;
    this.topmostModal = topmostModal;
    const cap = scene.nodeCapacity;
    if (items.byteLength % NV_OVERLAY_ITEM_SIZE !== 0) {
      throw new SceneError('missingSlab', `overlays ${items.byteLength} B is not a multiple of ${NV_OVERLAY_ITEM_SIZE}`);
    }
    this.count = items.byteLength / NV_OVERLAY_ITEM_SIZE;
    this.states = states;
    if (this.count > 0 && seen.length < cap) seen = new Uint32Array(cap);
    stamp = (stamp + 1) >>> 0;
    if (stamp === 0) {
      seen.fill(0);
      stamp = 1;
    }
    for (let i = 0; i < this.count; i++) {
      const at = i * OVL.size;
      const nid = items.getUint32(at + OVL.nodeId, true);
      const idx = scene.indexOf(nid);
      if (idx <= 0) throw new SceneError('invalidOverlay', `overlay ${i} node ${nid} dead, stale, or out of range`);
      if (seen[idx] === stamp) throw new SceneError('invalidOverlay', `overlay ${i} duplicates node ${nid}`);
      seen[idx] = stamp;
      const anchor = items.getUint32(at + OVL.anchorNodeId, true);
      if (anchor !== 0 && scene.indexOf(anchor) <= 0) {
        throw new SceneError('invalidOverlay', `overlay ${i} anchor ${anchor} dead, stale, or out of range`);
      }
      const x = items.getFloat32(at + OVL.x, true);
      const y = items.getFloat32(at + OVL.y, true);
      const w = items.getFloat32(at + OVL.width, true);
      const h = items.getFloat32(at + OVL.height, true);
      if (!Number.isFinite(x) || !Number.isFinite(y) || !Number.isFinite(w) || !Number.isFinite(h) || w < 0 || h < 0) {
        throw new SceneError('invalidOverlay', `overlay ${i} invalid rect`);
      }
      const flags = items.getUint16(at + OVL.flags, true);
      if (items.getUint8(at + OVL.layer) > NV_OVERLAY_LAYER_MAX || items.getUint8(at + OVL.placement) > NV_OVERLAY_PLACEMENT_MAX || (flags & ~NV_OVERLAY_FLAG_MASK) !== 0) {
        throw new SceneError('invalidOverlay', `overlay ${i} invalid flags/layer/placement`);
      }
      if (this.states[idx] !== NV_TOP_LAYER_STATE_HOISTED) {
        throw new SceneError('invalidTopLayerState', `overlay ${i} node ${nid} not hoisted`);
      }
    }
    if (this.count === 0) {
      this.items = items;
      this.treeLen = 0;
      this.borrowed = false;
      this.treeIds = EMPTY_U32;
      this.treeParents = EMPTY_U32;
      return;
    }
    if (treeScratch === null) {
      this.items = items;
      this.treeLen = cap;
      this.borrowed = true;
      this.treeIds = EMPTY_U32;
      this.treeParents = EMPTY_U32;
      return;
    }
    const scratch = treeScratch ?? new TopLayerTreeScratch();
    const byteLen = this.count * OVL.size;
    if (scratch.items.byteLength < byteLen) {
      const next = Math.max(byteLen, scratch.items.byteLength * 2);
      scratch.items = new Uint8Array(next);
      scratch.itemsView = new DataView(scratch.items.buffer);
    }
    const dst = scratch.itemsView;
    for (let off = 0; off < byteLen; off += 4) {
      dst.setUint32(off, items.getUint32(off, true), true);
    }
    this.items = dst;
    this.borrowed = false;
    this.treeLen = cap;
    if (scratch.ids.length < cap) {
      scratch.ids = new Uint32Array(cap);
      scratch.parents = new Uint32Array(cap);
    }
    this.treeIds = scratch.ids;
    this.treeParents = scratch.parents;
    for (let i = 0; i < cap; i++) {
      const live = i > 0 && scene.isLive(i);
      this.treeIds[i] = live ? scene.nodeId(i) : 0;
      this.treeParents[i] = live ? scene.parentId(i) : 0;
    }
  }

  // ---- items (back to front) ---------------------------------------------------------------

  nodeId(i: number): number {
    return this.items.getUint32(this.at(i) + OVL.nodeId, true);
  }

  /** Viewport-space origin and size (logical points). */
  x(i: number): number {
    return this.items.getFloat32(this.at(i) + OVL.x, true);
  }

  y(i: number): number {
    return this.items.getFloat32(this.at(i) + OVL.y, true);
  }

  width(i: number): number {
    return this.items.getFloat32(this.at(i) + OVL.width, true);
  }

  height(i: number): number {
    return this.items.getFloat32(this.at(i) + OVL.height, true);
  }

  /** `NV_OVERLAY_FLAG_*` bits. */
  flags(i: number): number {
    return this.items.getUint16(this.at(i) + OVL.flags, true);
  }

  /** `NV_OVERLAY_LAYER_*`. */
  layer(i: number): number {
    return this.items.getUint8(this.at(i) + OVL.layer);
  }

  /** Scrim color, RGBA8888 `r | g<<8 | b<<16 | a<<24` (unsigned); painted only with `hasBackdropScrim`. */
  backdropColor(i: number): number {
    return this.items.getUint32(this.at(i) + OVL.backdropColor, true);
  }

  /** Live `NodeId` of the resolved anchor, `0` when unanchored. */
  anchorNodeId(i: number): number {
    return this.items.getUint32(this.at(i) + OVL.anchorNodeId, true);
  }

  isModal(i: number): boolean {
    return (this.flags(i) & NV_OVERLAY_FLAG_MODAL) !== 0;
  }

  hasBackdropScrim(i: number): boolean {
    return (this.flags(i) & NV_OVERLAY_FLAG_BACKDROP_SCRIM) !== 0;
  }

  lightDismiss(i: number): boolean {
    return (this.flags(i) & NV_OVERLAY_FLAG_LIGHT_DISMISS) !== 0;
  }

  private at(i: number): number {
    if (!isIntIn(i, 0, this.count - 1)) throw new RangeError(`overlay ${i} outside ${this.count}`);
    return i * OVL.size;
  }

  // ---- policy ------------------------------------------------------------------------------

  /** Index of open overlay `nodeId`, or `-1`. */
  find(nodeId: number): number {
    const id = nodeId >>> 0;
    if (id === 0) return -1;
    for (let i = 0; i < this.count; i++) {
      if (this.items.getUint32(i * OVL.size + OVL.nodeId, true) === id) return i;
    }
    return -1;
  }

  /**
   * O(1) `NV_TOP_LAYER_STATE_*` of packed `nodeId` in the attached frame: `HOISTED` for an open
   * top-layer root, `HIDDEN` for a closed overlay root (its subtree stays alive but hidden), `NONE`
   * otherwise and for dead, stale, or out-of-range ids. Hosts never walk ancestors.
   */
  topLayerState(nodeId: number): number {
    const idx = this.scene.indexOf(nodeId);
    return idx <= 0 ? NV_TOP_LAYER_STATE_NONE : (this.states[idx] ?? NV_TOP_LAYER_STATE_NONE);
  }

  /** Inclusive containment over the captured (or borrowed) tree. O(depth). */
  isWithin(node: number, ancestor: number): boolean {
    let cur = node >>> 0;
    const target = ancestor >>> 0;
    if (this.borrowed) {
      for (let depth = 0; cur !== 0 && depth <= this.treeLen; depth++) {
        const idx = this.scene.indexOf(cur);
        if (idx <= 0) return false;
        if (cur === target) return true;
        cur = this.scene.parentId(idx);
      }
      return false;
    }
    for (let depth = 0; cur !== 0 && depth <= this.treeLen; depth++) {
      const idx = cur & 0xffffff;
      if (idx >= this.treeLen || this.treeIds[idx] !== cur) return false;
      if (cur === target) return true;
      cur = this.treeParents[idx]!;
    }
    return false;
  }

  /** {@link topLayerPress} over the captured items, `topmost_modal` fact and tree; stateless. */
  pressOutcome(x: number, y: number, hit: number, dismiss?: (nodeId: number) => void): TopLayerPress {
    return topLayerPressCount(this.items, this.count, this.topmostModal, x, y, hit >>> 0, this, dismiss);
  }
}
