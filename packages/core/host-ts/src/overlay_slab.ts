/**
 * The frame's top-layer overlays (`NveSceneView::overlays`, back to front) and `top_layer_states`,
 * validated once, plus the one host-side overlay policy every TS host shares: topmost modal, the
 * close-request target, and the pointer-press outcome (light dismiss with anchor exclusion, modal
 * barrier) of the Skia shell reference. Items are read by index, never decoded into objects.
 *
 * The items and the derived press policy (each overlay's enclosing open overlay, its anchor's
 * viewport box) are a snapshot: `pressOutcome`, `topmostModal`, and `topmostCloseRequestTarget`
 * stay valid after the frame's linear memory is reused. `topLayerState` / `topLayerRootOf` read the
 * frame and are valid only while it is.
 */
import {
  NVE_OVERLAY_FLAG_BACKDROP_SCRIM,
  NVE_OVERLAY_FLAG_CLOSE_ON_ESCAPE,
  NVE_OVERLAY_FLAG_LIGHT_DISMISS,
  NVE_OVERLAY_FLAG_MASK,
  NVE_OVERLAY_FLAG_MODAL,
  NVE_OVERLAY_ITEM_LAYOUT,
  NVE_OVERLAY_ITEM_SIZE,
  NVE_OVERLAY_LAYER_MAX,
  NVE_TOP_LAYER_STATE_HIDDEN,
  NVE_TOP_LAYER_STATE_HOISTED,
  NVE_TOP_LAYER_STATE_NONE,
} from './generated/nve_abi.generated.ts';
import { SceneError } from './scene_reader.ts';
import type { SceneReader } from './scene_reader.ts';
import { isIntIn } from './table_reader.ts';

const OVL = NVE_OVERLAY_ITEM_LAYOUT;

/** Outcome of {@link OverlaySlab.pressOutcome}. */
export const OverlayPress = {
  /** No open overlay reacts; the press reaches the scene. */
  none: 0,
  /** The press lands inside overlay `pressTarget`. */
  inside: 1,
  /** Send `close` to overlay `pressTarget`. */
  lightDismiss: 2,
  /** Modal `pressTarget` blocks the press (no close). */
  blockedByModal: 3,
} as const;
export type OverlayPress = (typeof OverlayPress)[keyof typeof OverlayPress];

/** Per-slot validation stamps shared by every slab: rejects duplicate ids in O(n) without clearing. */
let seen = new Uint32Array(0);
let stamp = 0;

export class OverlaySlab {
  readonly count: number;
  private readonly items: DataView;
  private readonly states: Uint8Array;
  private readonly parentOverlay: Int32Array;
  private readonly anchorBox: Float32Array;
  private readonly scene: SceneReader;
  private target = 0;

  /** Validates `items` and `states` against `scene`'s rows; throws `SceneError` on the first invalid entry. */
  constructor(scene: SceneReader, items: DataView, states: Uint8Array) {
    this.scene = scene;
    const cap = scene.nodeCapacity;
    if (items.byteLength % NVE_OVERLAY_ITEM_SIZE !== 0) {
      throw new SceneError('missingSlab', `overlays ${items.byteLength} B is not a multiple of ${NVE_OVERLAY_ITEM_SIZE}`);
    }
    this.count = items.byteLength / NVE_OVERLAY_ITEM_SIZE;
    if (states.length < cap) throw new SceneError('missingSlab', `topLayerStates ${states.length} < nodeCapacity ${cap}`);
    this.states = states.subarray(0, cap);
    const bad = this.states.findIndex((s) => s > NVE_TOP_LAYER_STATE_HIDDEN);
    if (bad >= 0) throw new SceneError('invalidTopLayerState', `topLayerStates[${bad}] = ${this.states[bad]}`);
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
      if (items.getUint8(at + OVL.layer) > NVE_OVERLAY_LAYER_MAX || items.getUint8(at + OVL.pad) !== 0 || (flags & ~NVE_OVERLAY_FLAG_MASK) !== 0) {
        throw new SceneError('invalidOverlay', `overlay ${i} invalid flags/layer/pad`);
      }
      if (this.states[idx] !== NVE_TOP_LAYER_STATE_HOISTED) {
        throw new SceneError('invalidTopLayerState', `overlay ${i} node ${nid} not hoisted`);
      }
    }
    this.items = this.count === 0 ? items : new DataView(items.buffer.slice(items.byteOffset, items.byteOffset + items.byteLength));
    this.parentOverlay = new Int32Array(this.count);
    this.anchorBox = new Float32Array(4 * this.count);
    this.derive();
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

  /** `NVE_OVERLAY_FLAG_*` bits. */
  flags(i: number): number {
    return this.items.getUint16(this.at(i) + OVL.flags, true);
  }

  /** `NVE_OVERLAY_LAYER_*`. */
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
    return (this.flags(i) & NVE_OVERLAY_FLAG_MODAL) !== 0;
  }

  hasBackdropScrim(i: number): boolean {
    return (this.flags(i) & NVE_OVERLAY_FLAG_BACKDROP_SCRIM) !== 0;
  }

  lightDismiss(i: number): boolean {
    return (this.flags(i) & NVE_OVERLAY_FLAG_LIGHT_DISMISS) !== 0;
  }

  /** Takes close requests (hosts forward `Escape` / Back as a key; the runtime closes). */
  closeOnEscape(i: number): boolean {
    return (this.flags(i) & NVE_OVERLAY_FLAG_CLOSE_ON_ESCAPE) !== 0;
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
   * O(1) `NVE_TOP_LAYER_STATE_*` of packed `nodeId` in the attached frame: `HOISTED` for an open
   * top-layer root, `HIDDEN` for a closed overlay root (its subtree stays alive but hidden), `NONE`
   * otherwise and for dead, stale, or out-of-range ids. Hosts never walk ancestors.
   */
  topLayerState(nodeId: number): number {
    const idx = this.scene.indexOf(nodeId);
    return idx <= 0 ? NVE_TOP_LAYER_STATE_NONE : (this.states[idx] ?? NVE_TOP_LAYER_STATE_NONE);
  }

  /**
   * The open top-layer root whose subtree holds `nodeId` (itself when it is one), or `0`: the
   * `hitRoot` of {@link pressOutcome} for a host that hit-tests the scene. O(depth).
   */
  topLayerRootOf(nodeId: number): number {
    let cur = nodeId >>> 0;
    for (let depth = 0; cur !== 0 && depth < this.scene.nodeCapacity; depth++) {
      const idx = this.scene.indexOf(cur);
      if (idx <= 0) return 0;
      if (this.states[idx] === NVE_TOP_LAYER_STATE_HOISTED) return cur;
      cur = this.scene.parentId(idx);
    }
    return 0;
  }

  /** Index of the topmost modal overlay, or `-1`: everything beneath it is inert. */
  topmostModal(): number {
    for (let i = this.count - 1; i >= 0; i--) if (this.isModal(i)) return i;
    return -1;
  }

  /**
   * The overlay the runtime closes on an unconsumed `Escape` / Back: front to back, the first modal
   * or close-on-escape overlay owns the request and closes only if close-on-escape
   * (`LaidOutScene::close_request_target`). A host that must answer "did you consume Back?"
   * synchronously consumes iff this is non-zero, and forwards the key either way.
   */
  topmostCloseRequestTarget(): number {
    for (let i = this.count - 1; i >= 0; i--) {
      const f = this.flags(i);
      if ((f & (NVE_OVERLAY_FLAG_MODAL | NVE_OVERLAY_FLAG_CLOSE_ON_ESCAPE)) !== 0) {
        return (f & NVE_OVERLAY_FLAG_CLOSE_ON_ESCAPE) !== 0 ? this.nodeId(i) : 0;
      }
    }
    return 0;
  }

  /**
   * Outcome of a primary pointer DOWN at viewport `(x, y)`; `hitRoot` is the open top-layer root
   * whose subtree the host's hit test landed in (`0`: none or unknown; see {@link topLayerRootOf}).
   * Front to back: inside an overlay (the hit is in its subtree, nested open overlays included, or
   * its box contains the point) ends the walk; a modal closes when light-dismissable and otherwise
   * blocks; a light-dismiss overlay closes unless the point is on its anchor's viewport box; manual
   * overlays let the press through. `pressTarget` names the overlay of a non-`none` outcome. Reads
   * only this snapshot: valid after the frame is released, allocation-free.
   */
  pressOutcome(x: number, y: number, hitRoot: number): OverlayPress {
    const hit = this.find(hitRoot);
    for (let i = this.count - 1; i >= 0; i--) {
      this.target = this.nodeId(i);
      if (this.encloses(i, hit) || contains(this.x(i), this.y(i), this.width(i), this.height(i), x, y)) return OverlayPress.inside;
      const f = this.flags(i);
      const dismiss = (f & NVE_OVERLAY_FLAG_LIGHT_DISMISS) !== 0;
      if ((f & NVE_OVERLAY_FLAG_MODAL) !== 0) return dismiss ? OverlayPress.lightDismiss : OverlayPress.blockedByModal;
      if (dismiss) {
        const a = 4 * i;
        const box = this.anchorBox;
        if (!contains(box[a]!, box[a + 1]!, box[a + 2]!, box[a + 3]!, x, y)) return OverlayPress.lightDismiss;
        break;
      }
    }
    this.target = 0;
    return OverlayPress.none;
  }

  /** Overlay node id of the last `pressOutcome` (`0` for `none`). */
  get pressTarget(): number {
    return this.target;
  }

  /** Overlay `outer` is overlay `inner` or encloses it through nested open overlays. */
  private encloses(outer: number, inner: number): boolean {
    for (let k = inner, depth = 0; k >= 0 && depth <= this.count; depth++) {
      if (k === outer) return true;
      k = this.parentOverlay[k]!;
    }
    return false;
  }

  /** Derives each overlay's enclosing open overlay and its anchor's viewport box from the frame. */
  private derive(): void {
    for (let i = 0; i < this.count; i++) {
      const parent = this.scene.parentId(this.scene.indexOf(this.nodeId(i)));
      this.parentOverlay[i] = parent === 0 ? -1 : this.find(this.topLayerRootOf(parent));
      this.anchorBox[4 * i + 2] = -1;
      const anchor = this.scene.indexOf(this.anchorNodeId(i));
      if (anchor > 0) {
        const [rx, ry, rw, rh] = this.scene.rect(anchor);
        const [dx, dy] = this.visualOffset(anchor);
        this.anchorBox.set([rx + dx, ry + dy, Math.max(rw, 0), Math.max(rh, 0)], 4 * i);
      }
    }
  }

  /**
   * Viewport-space offset of live slot `index`'s published (pre-scroll) rect: minus every scrolled
   * ancestor's shift, re-based onto the published origin of the open top-layer root it is hoisted
   * under.
   */
  visualOffset(index: number): [number, number] {
    let dx = 0;
    let dy = 0;
    for (let cur = index, depth = 0; cur > 0 && depth < this.scene.nodeCapacity; depth++) {
      if (cur !== index) {
        const [sx, sy] = this.scene.scrollShift(cur);
        dx -= sx;
        dy -= sy;
      }
      const k = this.states[cur] === NVE_TOP_LAYER_STATE_HOISTED ? this.find(this.scene.nodeId(cur)) : -1;
      if (k >= 0) {
        const [bx, by] = this.scene.rect(cur);
        dx += this.x(k) - bx;
        dy += this.y(k) - by;
        break;
      }
      const p = this.scene.indexOf(this.scene.parentId(cur));
      if (p <= 0 || p === cur) break;
      cur = p;
    }
    return [dx, dy];
  }
}

function contains(rx: number, ry: number, rw: number, rh: number, x: number, y: number): boolean {
  return rw >= 0 && x >= rx && y >= ry && x < rx + rw && y < ry + rh;
}
