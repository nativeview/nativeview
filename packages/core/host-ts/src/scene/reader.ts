/**
 * Validated zero-copy reader over one published `NvSceneView` — the one scene ABI every host
 * reads, published by `libnv_runtime` straight from `NodeStore` slabs (32-byte `NvNodeRow`s,
 * 16-byte `NvLayoutRect`s, text / children slabs, change sets, `NvTableView`s, scroll offsets).
 *
 * Mirrors the C++ `nv::host::SceneReader` and the Dart `SceneReader`: construction validates the
 * schema hash, every slab against its count, the text slab's UTF-8, every live node's child range,
 * every dirty / moved index, every table slot, and the scroll-offset order once; later reads are
 * O(1) bounds checks (out of range throws `RangeError`). The slabs come from the caller or from
 * wasm32 linear memory (`fromLinearMemory`, decoded in `scene_slabs.ts`).
 */
import {
  NV_LAYOUT_RECT_LAYOUT,
  NV_NODE_ROW_FLAG_INLINE,
  NV_NODE_ROW_FLAG_LIVE,
  NV_NODE_ROW_LAYOUT,
  NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB,
  NV_PARAGRAPH_NONE,
  NV_PARAGRAPH_SPAN_LAYOUT,
  NV_PARAGRAPH_SPAN_SIZE,
  NV_PARAM_OVERRIDE_KIND_MAX,
  NV_PARAM_OVERRIDE_LAYOUT,
  NV_SCROLL_OFFSET_LAYOUT,
  NV_TEXT_RUN_LAYOUT,
  NV_TEXT_RUN_SIZE,
  NV_TOP_LAYER_STATE_HOISTED,
} from '../generated/nv_abi.generated.ts';
import { SceneFactError, resolveSceneFacts } from '../generated/scene_facts.generated.ts';
import type { SceneFacts } from '../generated/scene_facts.generated.ts';
import { Key64 } from '../codec/key64.ts';
import { OverlaySlab, type TopLayerTreeScratch } from './overlay_slab.ts';
import { decodeParagraphRuns, decodeParagraphSpan } from './paragraph_slabs.ts';
import type { ParagraphSpan, TextRun } from './paragraph_slabs.ts';
import type { SceneLayout } from './layout.ts';
import {
  EMPTY,
  EMPTY_BYTES,
  SceneError,
  ascending,
  isBoundaryIn,
  recordCount,
  requireRecords,
  sceneSlabsFromLinearMemory,
  u32At,
} from './slabs.ts';
import type { SceneSlabs } from './slabs.ts';
import { NO_VAL_WORD, NODE_INDEX_MASK, TableReader, isIntIn } from './table_reader.ts';
import type { FieldSpec } from './table_reader.ts';
import { SceneValidationCache } from './validation_cache.ts';
import { UTF8_DECODER, isValidUtf8 } from '../codec/utf8.ts';

export type { ParagraphSpan, TextRun };
export { isTruncated } from './paragraph_slabs.ts';
export { SceneValidationCache };

const ZERO_EPOCH = new Key64(0, 0);

/** Highest table slot a 128-bit `table_set` can address. */
export const MAX_TABLE_SLOTS = 128;

// Record layouts come from the generated ABI (`nv codegen abi`), never hard-coded here.
const ROW = NV_NODE_ROW_LAYOUT;
const RECT = NV_LAYOUT_RECT_LAYOUT;
const SCROLL = NV_SCROLL_OFFSET_LAYOUT;
const SPAN = NV_PARAGRAPH_SPAN_LAYOUT;
const RUN = NV_TEXT_RUN_LAYOUT;
const PARAM_OV = NV_PARAM_OVERRIDE_LAYOUT;

export class SceneReader {
  /** Exact 64-bit frame counter. */
  readonly frameId: Key64;
  /** Slot capacity of rows / rects (slot 0 is the reserved null node). */
  readonly nodeCapacity: number;
  /** Bumped on every runtime scene reset: ids and caches of an earlier epoch are stale. */
  readonly sceneEpoch: number;
  /** Monotonic `text_slab` epoch (`Key64(0, 0)` = uncached). */
  readonly textSlabEpoch: Key64;
  /** Monotonic paragraph slab epoch (`Key64(0, 0)` = uncached). */
  readonly paragraphEpoch: Key64;
  readonly dirtyCount: number;
  readonly movedCount: number;
  readonly removedCount: number;
  readonly dirtyResourceCount: number;
  readonly scrollCount: number;
  readonly paragraphCount: number;
  readonly paragraphRunCount: number;
  readonly paramOverrideCount: number;
  readonly tables: readonly TableReader[];
  readonly textSlab: Uint8Array;
  readonly paragraphTextSlab: Uint8Array;
  /** Open top-layer overlays, `top_layer_states`, and the shared host overlay policy. */
  readonly overlays: OverlaySlab;
  private readonly rows: DataView;
  private readonly rects: DataView;
  private readonly children: DataView;
  private readonly childLen: number;
  private readonly dirty: DataView;
  private readonly moved: DataView;
  private readonly removed: DataView;
  private readonly resources: DataView;
  private readonly scroll: DataView;
  private readonly nodeToPara: DataView;
  private readonly paras: DataView;
  private readonly paraRuns: DataView;
  private readonly paramOv: DataView;
  /** The frame's validated scene facts (`closeTarget`, `topmostModal`, `topLayerStates`): the runtime's answers. */
  readonly facts: SceneFacts;
  private readonly bySlot: (TableReader | undefined)[];

  /** Wraps per-slab views; throws `SceneError` when the schema, a slab, a range, or a table is invalid. */
  /** `treeScratch`: the reused overlay tree capture (`null` for borrowed synchronous view; see {@link TopLayerTreeScratch}). */
  /** `validationCache`: optional per-session cache skipping steady-state UTF-8 & paragraph re-validation. */
  constructor(s: SceneSlabs, treeScratch?: TopLayerTreeScratch | null, validationCache?: SceneValidationCache) {
    try {
      if (!s.schemaHash.equals(s.expectedSchema)) {
        throw new SceneError('schemaMismatch', `expected ${s.expectedSchema}, got ${s.schemaHash}`);
      }
      const cap = s.nodeCapacity;
      requireRecords(s.rows, cap, ROW.size, 'rows');
      requireRecords(s.rects, cap, RECT.size, 'rects');
      const sceneEpoch = s.sceneEpoch ?? 0;
      const textSlabEpoch = s.textSlabEpoch ?? ZERO_EPOCH;
      const paragraphEpoch = s.paragraphEpoch ?? ZERO_EPOCH;
      const textSlabMatched = validationCache?.matchesTextSlab(sceneEpoch, textSlabEpoch, s.textSlab) ?? false;
      if (!textSlabMatched && !isValidUtf8(s.textSlab)) throw new SceneError('invalidUtf8', 'textSlab');
      const paraText = s.paragraphText ?? EMPTY_BYTES;
      this.frameId = s.frameId;
      this.nodeCapacity = cap;
      this.sceneEpoch = sceneEpoch;
      this.textSlabEpoch = textSlabEpoch;
      this.paragraphEpoch = paragraphEpoch;
      this.rows = s.rows;
      this.rects = s.rects;
      this.textSlab = s.textSlab;
      this.paragraphTextSlab = paraText;
      this.children = s.childrenSlab;
      this.dirty = s.dirtyIndices;
      this.moved = s.movedIndices ?? EMPTY;
      this.removed = s.removedIds;
      this.resources = s.dirtyResources ?? EMPTY;
      this.scroll = s.scrollOffsets ?? EMPTY;
      this.nodeToPara = s.nodeToParagraph ?? EMPTY;
      this.paras = s.paragraphs ?? EMPTY;
      this.paraRuns = s.paragraphRuns ?? EMPTY;
      this.paramOv = s.paramOverrides ?? EMPTY;
      this.dirtyCount = recordCount(this.dirty, 4, 'dirtyIndices');
      this.movedCount = recordCount(this.moved, 4, 'movedIndices');
      this.removedCount = recordCount(this.removed, 4, 'removedIds');
      this.dirtyResourceCount = recordCount(this.resources, 4, 'dirtyResources');
      this.scrollCount = recordCount(this.scroll, SCROLL.size, 'scrollOffsets');
      this.paragraphCount = recordCount(this.paras, NV_PARAGRAPH_SPAN_SIZE, 'paragraphs');
      this.paragraphRunCount = recordCount(this.paraRuns, NV_TEXT_RUN_SIZE, 'paragraphRuns');
      this.paramOverrideCount = recordCount(this.paramOv, PARAM_OV.size, 'paramOverrides');
      if (this.paragraphCount > 0 || this.nodeToPara.byteLength > 0) {
        requireRecords(this.nodeToPara, cap, 4, 'nodeToParagraph');
      }
      const paragraphMatched =
        validationCache?.matchesParagraphs(
          textSlabMatched,
          paragraphEpoch,
          cap,
          this.nodeToPara,
          this.paras,
          this.paraRuns,
          this.paragraphTextSlab,
        ) ?? false;
      if (!paragraphMatched && paraText.length > 0 && !isValidUtf8(paraText)) {
        throw new SceneError('invalidUtf8', 'paragraphText');
      }
      try {
        this.facts = resolveSceneFacts(s.facts, cap, (id) => this.indexOf(id) >= 0);
      } catch (e) {
        if (e instanceof SceneFactError) throw new SceneError('invalidSceneFact', e.message);
        throw e;
      }
      if (!paragraphMatched) {
        if (this.paragraphCount > 0 || this.nodeToPara.byteLength > 0) {
          for (let i = 0; i < cap; i++) {
            const slot = this.nodeToPara.getUint32(i * 4, true);
            if (slot !== NV_PARAGRAPH_NONE && slot >= this.paragraphCount) {
              throw new SceneError('invalidParagraph', `nodeToParagraph[${i}] = ${slot} >= ${this.paragraphCount}`);
            }
          }
        }
        for (let p = 0; p < this.paragraphCount; p++) {
          const at = p * SPAN.size;
          const tOff = this.paras.getUint32(at + SPAN.textOff, true);
          const tLen = this.paras.getUint32(at + SPAN.textLen, true);
          const rOff = this.paras.getUint32(at + SPAN.runOff, true);
          const rLen = this.paras.getUint32(at + SPAN.runLen, true);
          const flags = this.paras.getUint8(at + SPAN.flags);
          const slab = (flags & NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB) !== 0 ? this.textSlab : this.paragraphTextSlab;
          if (tOff > slab.length || tLen > slab.length - tOff || !isBoundaryIn(slab, tOff) || !isBoundaryIn(slab, tOff + tLen)) {
            throw new SceneError('invalidParagraph', `paragraph ${p} text [${tOff}, +${tLen}) outside ${slab.length}`);
          }
          const fOff = this.paras.getUint32(at + SPAN.fullTextOff, true);
          const fLen = this.paras.getUint32(at + SPAN.fullTextLen, true);
          if (fOff > slab.length || fLen > slab.length - fOff || !isBoundaryIn(slab, fOff) || !isBoundaryIn(slab, fOff + fLen)) {
            throw new SceneError('invalidParagraph', `paragraph ${p} full text [${fOff}, +${fLen}) outside ${slab.length}`);
          }
          if (rOff > this.paragraphRunCount || rLen > this.paragraphRunCount - rOff || (tLen === 0 && rLen > 0)) {
            throw new SceneError('invalidParagraph', `paragraph ${p} runs [${rOff}, +${rLen}) outside ${this.paragraphRunCount}`);
          }
          let cursor = 0;
          for (let k = 0; k < rLen; k++) {
            const rat = (rOff + k) * RUN.size;
            const rtOff = this.paraRuns.getUint32(rat + RUN.textOff, true);
            const rtLen = this.paraRuns.getUint32(rat + RUN.textLen, true);
            if (rtOff !== cursor || rtLen > tLen - cursor) {
              throw new SceneError('invalidParagraph', `paragraph ${p} run ${k} non-contiguous [${rtOff}, +${rtLen})`);
            }
            cursor += rtLen;
            if (!isBoundaryIn(slab, tOff + cursor)) {
              throw new SceneError('invalidParagraph', `paragraph ${p} run ${k} splits UTF-8 code point`);
            }
          }
          if (cursor !== tLen) {
            throw new SceneError('invalidParagraph', `paragraph ${p} runs cover ${cursor} of ${tLen} bytes`);
          }
        }
      }
      // Child ranges are checked when read (`childCount`), never by an O(capacity) walk here.
      this.childLen = recordCount(this.children, 4, 'childrenSlab');
      for (const [what, view, count] of [
        ['dirty', this.dirty, this.dirtyCount],
        ['moved', this.moved, this.movedCount],
      ] as const) {
        for (let i = 0; i < count; i++) {
          const index = view.getUint32(i * 4, true);
          if (index >= cap) throw new SceneError('missingSlab', `${what} index ${index} >= capacity ${cap}`);
        }
      }
      this.tables = s.tables ?? [];
      this.bySlot = new Array<TableReader | undefined>(MAX_TABLE_SLOTS);
      for (const t of this.tables) {
        if (!isIntIn(t.slot, 0, MAX_TABLE_SLOTS - 1) || this.bySlot[t.slot] !== undefined) {
          throw new SceneError('invalidTable', `table ${t.key} slot ${t.slot} invalid or duplicated`);
        }
        this.bySlot[t.slot] = t;
      }
      ascending(this.scroll, this.scrollCount, SCROLL.size, 'scroll offset node ids');
      ascending(this.resources, this.dirtyResourceCount, 4, 'dirty resource ids');
      for (let i = 0, pNode = 0, pHi = 0, pLo = 0; i < this.paramOverrideCount; i++) {
        const at = i * PARAM_OV.size;
        const node = this.paramOv.getUint32(at + PARAM_OV.nodeId, true);
        const kind = this.paramOv.getUint32(at + PARAM_OV.kind, true);
        const lo = this.paramOv.getUint32(at + PARAM_OV.key, true);
        const hi = this.paramOv.getUint32(at + PARAM_OV.key + 4, true);
        if (kind > NV_PARAM_OVERRIDE_KIND_MAX) throw new SceneError('missingSlab', `param override kind ${kind}`);
        if (i > 0 && (node < pNode || (node === pNode && (hi < pHi || (hi === pHi && lo <= pLo))))) {
          throw new SceneError('missingSlab', `param overrides not strictly ascending at ${node}`);
        }
        pNode = node; pHi = hi; pLo = lo;
      }
      this.overlays = new OverlaySlab(this, s.overlays ?? EMPTY, this.facts.topLayerStates, this.facts.topmostModal, treeScratch);
      // The close target and the topmost modal are open overlays (liveness checked by resolve).
      this.requireHoisted(this.facts.closeTarget, 'close target');
      this.requireHoisted(this.facts.topmostModal, 'topmost modal');
      validationCache?.commit(
        sceneEpoch,
        textSlabEpoch,
        this.textSlab,
        paragraphEpoch,
        cap,
        this.nodeToPara,
        this.paras,
        this.paraRuns,
        this.paragraphTextSlab,
        textSlabMatched,
        paragraphMatched,
      );
    } catch (e) {
      validationCache?.reset();
      throw e;
    }
  }

  private requireHoisted(nodeId: number, what: string): void {
    if (nodeId !== 0 && this.facts.topLayerStates[nodeId & NODE_INDEX_MASK] !== NV_TOP_LAYER_STATE_HOISTED) {
      throw new SceneError('invalidTopLayerState', `${what} node ${nodeId} not hoisted`);
    }
  }

  /** Reads the `NvSceneView` at `viewPtr` inside wasm32 linear memory (zero copy). */
  static fromLinearMemory(
    memory: ArrayBuffer,
    viewPtr: number,
    layout: SceneLayout,
    expectedSchema: Key64,
    treeScratch?: TopLayerTreeScratch | null,
    validationCache?: SceneValidationCache,
  ): SceneReader {
    try {
      return new SceneReader(sceneSlabsFromLinearMemory(memory, viewPtr, layout, expectedSchema), treeScratch, validationCache);
    } catch (e) {
      validationCache?.reset();
      throw e;
    }
  }

  // ---- node rows -----------------------------------------------------------------------------

  isLive(index: number): boolean {
    return isIntIn(index, 1, this.nodeCapacity - 1) && (this.rows.getUint8(index * ROW.size + ROW.flags) & NV_NODE_ROW_FLAG_LIVE) !== 0;
  }

  isInline(index: number): boolean {
    return this.isLive(index) && (this.rows.getUint8(index * ROW.size + ROW.flags) & NV_NODE_ROW_FLAG_INLINE) !== 0;
  }

  /** Compact paragraph slot for live node `index`, or `-1` when dead, unmapped, or owner-mismatched. */
  paragraphSlot(index: number): number {
    if (this.paragraphCount === 0 || !this.isLive(index) || this.nodeToPara.byteLength < (index + 1) * 4) return -1;
    const slot = this.nodeToPara.getUint32(index * 4, true);
    if (slot === NV_PARAGRAPH_NONE || slot >= this.paragraphCount) return -1;
    const owner = this.paras.getUint32(slot * SPAN.size + SPAN.ownerNodeId, true);
    return owner === this.nodeId(index) ? slot : -1;
  }

  /** Decoded span descriptor of compiled paragraph `slot`. */
  paragraphSpan(slot: number): ParagraphSpan {
    if (!isIntIn(slot, 0, this.paragraphCount - 1)) throw new RangeError(`paragraph ${slot} outside ${this.paragraphCount}`);
    return decodeParagraphSpan(this.paras, slot);
  }

  /** Painted UTF-8 text of compiled paragraph `slot` (the `text-overflow` cut while one applies). */
  paragraphText(slot: number): string {
    const sp = this.paragraphSpan(slot);
    return this.paragraphSlice(sp, sp.textOff, sp.textLen);
  }

  /** Logical (never truncated) text of compiled paragraph `slot`: what screen readers read. */
  paragraphFullText(slot: number): string {
    const sp = this.paragraphSpan(slot);
    return this.paragraphSlice(sp, sp.fullTextOff, sp.fullTextLen);
  }

  private paragraphSlice(sp: ParagraphSpan, off: number, len: number): string {
    if ((sp.flags & NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB) !== 0) return this.text(off, len);
    const size = this.paragraphTextSlab.length;
    if (!(isIntIn(off, 0, size) && isIntIn(len, 0, size - off))) {
      throw new RangeError(`paragraphText [${off}, +${len}) outside (${size})`);
    }
    return UTF8_DECODER.decode(this.paragraphTextSlab.subarray(off, off + len));
  }

  /** Styled runs of compiled paragraph `slot`. */
  paragraphRuns(slot: number): TextRun[] {
    const sp = this.paragraphSpan(slot);
    return decodeParagraphRuns(this.paraRuns, sp.runOff, sp.runLen);
  }

  /** UTF-8 slice of `run` inside compiled paragraph `slot`. */
  runText(slot: number, run: TextRun): string {
    const sp = this.paragraphSpan(slot);
    return this.paragraphSlice(sp, sp.textOff + run.textOff, run.textLen);
  }

  generation(index: number): number {
    return this.rows.getUint8(this.rowAt(index) + ROW.generation);
  }

  primarySlot(index: number): number {
    return this.rows.getUint8(this.rowAt(index) + ROW.primarySlot);
  }

  effects(index: number): number {
    return this.rows.getUint8(this.rowAt(index) + ROW.effects);
  }

  flags(index: number): number {
    return this.rows.getUint8(this.rowAt(index) + ROW.flags);
  }

  /** Raw parent `NodeId` (`0` = root / detached). */
  parentId(index: number): number {
    return this.rows.getUint32(this.rowAt(index) + ROW.parent, true);
  }

  /** `true` when table `slot` is attached to node `index`. */
  hasTable(index: number, slot: number): boolean {
    if (!isIntIn(slot, 0, MAX_TABLE_SLOTS - 1) || !isIntIn(index, 1, this.nodeCapacity - 1)) return false;
    return ((this.rows.getUint32(index * ROW.size + (slot >>> 5) * 4, true) >>> (slot & 31)) & 1) !== 0;
  }

  /** Raw `NodeId` of live slot `index`. */
  nodeId(index: number): number {
    return ((this.generation(index) << 24) | index) >>> 0;
  }

  /** Slot index of raw `nodeId`, or `-1` when it is null, stale, or dead. */
  indexOf(nodeId: number): number {
    const index = nodeId & NODE_INDEX_MASK;
    return this.isLive(index) && this.generation(index) === (nodeId >>> 24) ? index : -1;
  }

  private rowAt(index: number): number {
    if (!isIntIn(index, 0, this.nodeCapacity - 1)) throw new RangeError(`node ${index} outside capacity ${this.nodeCapacity}`);
    return index * ROW.size;
  }

  // ---- layout rects --------------------------------------------------------------------------

  /** Absolute pre-scroll rect `[x, y, width, height]` of node `index`. */
  rect(index: number): [number, number, number, number] {
    const at = (this.rowAt(index) / ROW.size) * RECT.size;
    const r = this.rects;
    return [r.getFloat32(at + RECT.x, true), r.getFloat32(at + RECT.y, true), r.getFloat32(at + RECT.width, true), r.getFloat32(at + RECT.height, true)];
  }

  // ---- scroll offsets ------------------------------------------------------------------------

  /** Visual child shift `[x, y]` of live node `index`; `[0, 0]` when not scrolled. O(log scrollCount). */
  scrollShift(index: number): [number, number] {
    if (!this.isLive(index)) return [0, 0];
    const id = this.nodeId(index);
    let lo = 0;
    let hi = this.scrollCount;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      const at = mid * SCROLL.size;
      const node = this.scroll.getUint32(at + SCROLL.nodeId, true);
      if (node === id) return [this.scroll.getFloat32(at + SCROLL.x, true), this.scroll.getFloat32(at + SCROLL.y, true)];
      if (node < id) lo = mid + 1;
      else hi = mid;
    }
    return [0, 0];
  }

  // ---- parameter overrides -------------------------------------------------------------------

  private paramAt(i: number): number {
    if (!isIntIn(i, 0, this.paramOverrideCount - 1)) throw new RangeError(`paramOverride ${i} outside ${this.paramOverrideCount}`);
    return i * PARAM_OV.size;
  }
  paramOverrideNodeId(i: number): number { return this.paramOv.getUint32(this.paramAt(i) + PARAM_OV.nodeId, true); }
  paramOverrideKind(i: number): number { return this.paramOv.getUint32(this.paramAt(i) + PARAM_OV.kind, true); }
  paramOverrideKey(i: number): Key64 {
    const at = this.paramAt(i) + PARAM_OV.key;
    return new Key64(this.paramOv.getUint32(at, true), this.paramOv.getUint32(at + 4, true));
  }
  paramOverrideFloat(i: number, lane: number): number {
    if (!isIntIn(lane, 0, 3)) throw new RangeError(`paramOverride lane ${lane} outside 0..3`);
    return this.paramOv.getFloat32(this.paramAt(i) + PARAM_OV.values + lane * 4, true);
  }
  paramOverrideInt(i: number): number { return this.paramOv.getInt32(this.paramAt(i) + PARAM_OV.values, true); }
  /** O(log N) half-open `[start, end)` index range for packed `nodeId`. */
  paramOverridesRange(nodeId: number): [number, number] {
    const target = nodeId >>> 0;
    let lo = 0, hi = this.paramOverrideCount;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (this.paramOv.getUint32(mid * PARAM_OV.size + PARAM_OV.nodeId, true) < target) lo = mid + 1; else hi = mid;
    }
    const start = lo; hi = this.paramOverrideCount;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (this.paramOv.getUint32(mid * PARAM_OV.size + PARAM_OV.nodeId, true) <= target) lo = mid + 1; else hi = mid;
    }
    return [start, lo];
  }
  /** Zero-allocation O(log N) visitor over parameter override indices for packed `nodeId`. */
  forEachParamOverride(nodeId: number, fn: (index: number) => void): void {
    const [start, end] = this.paramOverridesRange(nodeId);
    for (let i = start; i < end; i++) fn(i);
  }

  // ---- children ------------------------------------------------------------------------------

  /** Child count of node `index` (`0` when dead); a child range outside the slab throws `SceneError`. */
  childCount(index: number): number {
    if (!this.isLive(index)) return 0;
    const off = this.rows.getUint32(index * ROW.size + ROW.childOff, true);
    const len = this.rows.getUint32(index * ROW.size + ROW.childLen, true);
    if (off > this.childLen || len > this.childLen - off) {
      throw new SceneError('missingSlab', `node ${index} children [${off}, +${len}) outside slab (${this.childLen})`);
    }
    return len;
  }

  /** Raw child `NodeId` `i` of node `index` in paint order. */
  childId(index: number, i: number): number {
    const count = this.childCount(index);
    if (!isIntIn(i, 0, count - 1)) throw new RangeError(`child ${i} outside ${count}`);
    return this.children.getUint32((this.rows.getUint32(index * ROW.size + ROW.childOff, true) + i) * 4, true);
  }

  // ---- change sets ---------------------------------------------------------------------------

  dirtyIndex(i: number): number {
    return u32At(this.dirty, i, this.dirtyCount, 'dirty');
  }

  movedIndex(i: number): number {
    return u32At(this.moved, i, this.movedCount, 'moved');
  }

  removedId(i: number): number {
    return u32At(this.removed, i, this.removedCount, 'removed');
  }

  dirtyResource(i: number): number {
    return u32At(this.resources, i, this.dirtyResourceCount, 'dirty resource');
  }

  // ---- text ----------------------------------------------------------------------------------

  /** View of `textSlab[offset .. offset + len)`; throws when out of range or not on UTF-8 boundaries. */
  textBytes(offset: number, len: number): Uint8Array {
    const size = this.textSlab.length;
    if (!(isIntIn(offset, 0, size) && isIntIn(len, 0, size - offset)) || !this.isBoundary(offset) || !this.isBoundary(offset + len)) {
      throw new RangeError(`text [${offset}, +${len}) outside textSlab (${size}) or splits a code point`);
    }
    return this.textSlab.subarray(offset, offset + len);
  }

  /** Text at `[offset, offset + len)`; a leading U+FEFF is kept (never stripped). */
  text(offset: number, len: number): string {
    return UTF8_DECODER.decode(this.textBytes(offset, len));
  }

  private isBoundary(at: number): boolean {
    return isBoundaryIn(this.textSlab, at);
  }

  // ---- tables --------------------------------------------------------------------------------

  /** Published table with `key`, or `null` (O(tables)). */
  findTable(key: Key64): TableReader | null {
    return this.tables.find((t) => t.key.equals(key)) ?? null;
  }

  /** Published table bound to `slot`, or `null`. */
  tableAtSlot(slot: number): TableReader | null {
    return isIntIn(slot, 0, MAX_TABLE_SLOTS - 1) ? (this.bySlot[slot] ?? null) : null;
  }

  /**
   * Row of live node `index` in `table`, or `-1` when the table is absent or not attached to it;
   * O(1). A sparse row must be owned by the node's current `NodeId` (generation checked), so a
   * freed slot with stale `table_set` bits never resolves.
   */
  rowOf(table: TableReader | null, index: number): number {
    if (table === null || !this.isLive(index) || !this.hasTable(index, table.slot)) return -1;
    return (table.isSparse ? table.rowOf(this.nodeId(index)) : table.rowOfNode(index)) ?? -1;
  }

  /** Text of `str` field `f` in `row` of `table`. */
  str(table: TableReader, row: number, f: FieldSpec): string {
    const { offset, len } = table.str(row, f);
    return this.text(offset, len);
  }

  /**
   * Resolves the effective row of field `f` for live node `index`, walking up the parent chain for
   * `#[nv_table(inherited)]` fields (`f.inherits === true`) until a row has `f.explicitBit` set.
   * Returns `-1` when no row sets `f` (caller falls back to the table's generated `defaults`).
   * Bounded by `nodeCapacity` hops so a cyclic parent chain never loops forever.
   */
  inheritedRow(table: TableReader | null, index: number, f: FieldSpec): number {
    if (table === null || !this.isLive(index)) return -1;
    if (!f.inherits) {
      const r = this.rowOf(table, index);
      return r !== -1 && table.isExplicit(r, f) ? r : -1;
    }
    let cur = index;
    for (let steps = 0; steps < this.nodeCapacity; steps++) {
      const r = this.rowOf(table, cur);
      if (r !== -1 && table.isExplicit(r, f)) return r;
      const p = this.parentId(cur);
      if (p === 0) break;
      const next = this.indexOf(p);
      if (next < 0) break;
      cur = next;
    }
    return -1;
  }

  /** `EventSet<E>` listener bitmask of live node `index` on `table` (`0` if unattached or `NO_VAL_WORD`). */
  eventMask(table: TableReader | null, index: number, eventsWord: number): number {
    if (eventsWord === NO_VAL_WORD) return 0;
    const r = this.rowOf(table, index);
    return r < 0 ? 0 : table!.eventMask(r, eventsWord);
  }

  /** `true` when live node `index` subscribes to `eventId` (`0..=31`) in `table`'s `eventsWord`. */
  hasEvent(table: TableReader | null, index: number, eventsWord: number, eventId: number): boolean {
    const mask = this.eventMask(table, index, eventsWord);
    return isIntIn(eventId, 0, 31) && ((mask >>> eventId) & 1) !== 0;
  }
}
