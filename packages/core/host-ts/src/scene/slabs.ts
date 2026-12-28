/**
 * The borrowed slabs of one `NvSceneView` frame (`SceneSlabs`), the `SceneError` every scene check
 * throws, the per-slab ingress checks, and the zero-copy read of a view out of wasm32 linear memory
 * through the generated `NV_SCENE_LAYOUT_WASM32` offsets, so this static runtime never hard-codes
 * a layout. `SceneReader` validates the cross-slab invariants on top.
 */
import {
  NV_LAYOUT_RECT_LAYOUT,
  NV_NODE_ROW_LAYOUT,
  NV_OVERLAY_ITEM_SIZE,
  NV_PARAGRAPH_SPAN_SIZE,
  NV_PARAM_OVERRIDE_SIZE,
  NV_ROW_INDEX_PAGE_LEN,
  NV_SCENE_FACT_MAX,
  NV_SCROLL_OFFSET_LAYOUT,
  NV_TEXT_RUN_SIZE,
} from '../generated/nv_abi.generated.ts';
import type { SceneFactEntry } from '../generated/scene_facts.generated.ts';
import { Key64 } from '../codec/key64.ts';
import type { SceneLayout } from './layout.ts';
import { MAX_TABLE_WORDS, TableReader, isIntIn } from './table_reader.ts';

const ROW = NV_NODE_ROW_LAYOUT;
const RECT = NV_LAYOUT_RECT_LAYOUT;
const SCROLL = NV_SCROLL_OFFSET_LAYOUT;

export type SceneErrorKind =
  | 'schemaMismatch'
  | 'missingSlab'
  | 'invalidUtf8'
  | 'invalidTable'
  | 'invalidParagraph'
  | 'invalidOverlay'
  | 'invalidSceneFact'
  | 'invalidTopLayerState';

export class SceneError extends Error {
  readonly kind: SceneErrorKind;

  constructor(kind: SceneErrorKind, detail: string) {
    super(`${kind}: ${detail}`);
    this.name = 'SceneError';
    this.kind = kind;
  }
}

/** Borrowed slabs of one frame; every `DataView` is little-endian and sized to at least its count. */
export interface SceneSlabs {
  readonly expectedSchema: Key64;
  readonly schemaHash: Key64;
  readonly frameId: Key64;
  readonly nodeCapacity: number;
  readonly rows: DataView;
  readonly rects: DataView;
  readonly textSlab: Uint8Array;
  readonly childrenSlab: DataView;
  readonly dirtyIndices: DataView;
  readonly removedIds: DataView;
  readonly tables?: readonly TableReader[];
  readonly scrollOffsets?: DataView;
  readonly sceneEpoch?: number;
  readonly textSlabEpoch?: Key64;
  readonly paragraphEpoch?: Key64;
  readonly dirtyResources?: DataView;
  readonly movedIndices?: DataView;
  readonly nodeToParagraph?: DataView;
  readonly paragraphs?: DataView;
  readonly paragraphRuns?: DataView;
  readonly paragraphText?: Uint8Array;
  readonly overlays?: DataView;
  readonly paramOverrides?: DataView;
  /** The `NvSceneView::facts` entries (resolved by the generated `resolveSceneFacts`). */
  readonly facts: readonly SceneFactEntry[];
}

export const EMPTY = new DataView(new ArrayBuffer(0));
export const EMPTY_BYTES = new Uint8Array(0);

/** Reads the `NvSceneView` at `viewPtr` inside wasm32 linear memory (zero copy). */
export function sceneSlabsFromLinearMemory(memory: ArrayBuffer, viewPtr: number, layout: SceneLayout, expectedSchema: Key64): SceneSlabs {
  const mem = new DataView(memory);
  const u32 = (at: number): number => {
    if (!isIntIn(at, 0, mem.byteLength - 4)) {
      throw new SceneError('missingSlab', `read at ${at} outside memory (${mem.byteLength})`);
    }
    return mem.getUint32(at, true);
  };
  // `count` is a u32 and `size <= 32`: the product is an exact double, and any value past the
  // memory end fails the bounds check.
  const slab = (ptr: number, count: number, size: number, what: string): DataView => {
    const bytes = count * size;
    if (bytes === 0) return EMPTY;
    if (ptr === 0 || ptr + bytes > mem.byteLength) throw new SceneError('missingSlab', `${what} [${ptr}, +${bytes}) outside memory`);
    return new DataView(memory, ptr, bytes);
  };
  const h = viewPtr;
  const key = (at: number): Key64 => new Key64(u32(h + at), u32(h + at + 4));
  const schema = key(layout.schemaHash);
  if (!schema.equals(expectedSchema)) throw new SceneError('schemaMismatch', `expected ${expectedSchema}, got ${schema}`);
  const field = (at: number): number => u32(h + at);
  const tl = layout.tableView;
  if (!isIntIn(tl.stride, 1, 0xffff_ffff)) throw new SceneError('missingSlab', `table view stride ${tl.stride}`);
  const tableCount = field(layout.tableCount);
  const tablesBase = field(layout.tables);
  if (tableCount > 0 && (tablesBase === 0 || tablesBase + tableCount * tl.stride > mem.byteLength)) {
    throw new SceneError('invalidTable', `tables [${tablesBase}, x${tableCount}) outside memory`);
  }
  const tables: TableReader[] = [];
  for (let i = 0; i < tableCount; i++) {
    const t = tablesBase + i * tl.stride;
    const words = u32(t + tl.words);
    if (!isIntIn(words, 1, MAX_TABLE_WORDS)) throw new SceneError('invalidTable', `table ${i}: words ${words}`);
    try {
      const rowCount = u32(t + tl.rowCount);
      const tableDirty = u32(t + tl.dirtyCount);
      const tableDetached = u32(t + tl.detachedCount);
      const ownersPtr = u32(t + tl.owners);
      tables.push(
        new TableReader({
          key: new Key64(u32(t + tl.keyLo), u32(t + tl.keyHi)),
          slot: u32(t + tl.slot),
          words,
          rowCount,
          rows: slab(u32(t + tl.rows), rowCount * words, 4, `table ${i} rows`),
          owners: ownersPtr === 0 ? null : slab(ownersPtr, rowCount, 4, `table ${i} owners`),
          dirtyOwners: slab(u32(t + tl.dirtyOwners), tableDirty, 4, `table ${i} dirtyOwners`),
          dirtyCount: tableDirty,
          detachedOwners: slab(u32(t + tl.detachedOwners), tableDetached, 4, `table ${i} detachedOwners`),
          detachedCount: tableDetached,
          rowIndexDir: slab(u32(t + tl.rowIndexDir), u32(t + tl.rowIndexDirLen), 4, `table ${i} rowIndexDir`),
          rowIndexPages: slab(u32(t + tl.rowIndexPages), u32(t + tl.rowIndexPageCount) * NV_ROW_INDEX_PAGE_LEN, 4, `table ${i} rowIndexPages`),
        }),
      );
    } catch (e) {
      if (e instanceof SceneError) throw e;
      throw new SceneError('invalidTable', `table ${i}: ${(e as Error).message}`);
    }
  }
  const cap = field(layout.nodeCapacity);
  const text = slab(field(layout.textSlab), field(layout.textSlabLen), 1, 'textSlab');
  const paraCount = field(layout.paragraphCount);
  const n2pPtr = field(layout.nodeToParagraph);
  const paraText = slab(field(layout.paragraphText), field(layout.paragraphTextLen), 1, 'paragraphText');
  const fl = layout.sceneFact;
  const factCount = field(layout.factCount);
  if (factCount > NV_SCENE_FACT_MAX) throw new SceneError('invalidSceneFact', `${factCount} facts > ${NV_SCENE_FACT_MAX}`);
  const factsView = slab(field(layout.facts), factCount, fl.size, 'facts');
  const facts: SceneFactEntry[] = [];
  for (let i = 0; i < factCount; i++) {
    const f = factsView.byteOffset + i * fl.size;
    const stride = u32(f + fl.stride);
    const count = u32(f + fl.count);
    const data = slab(u32(f + fl.data), count * stride, 1, `fact ${i} data`);
    facts.push({
      idLo: u32(f + fl.factId),
      idHi: u32(f + fl.factId + 4),
      stride,
      count,
      data: new Uint8Array(data.buffer, data.byteOffset, data.byteLength),
    });
  }
  return {
    expectedSchema,
    schemaHash: schema,
    frameId: key(layout.frameId),
    nodeCapacity: cap,
    rows: slab(field(layout.rows), cap, ROW.size, 'rows'),
    rects: slab(field(layout.rects), cap, RECT.size, 'rects'),
    textSlab: new Uint8Array(text.buffer, text.byteOffset, text.byteLength),
    childrenSlab: slab(field(layout.childrenSlab), field(layout.childrenSlabLen), 4, 'childrenSlab'),
    dirtyIndices: slab(field(layout.dirtyIndices), field(layout.dirtyCount), 4, 'dirtyIndices'),
    removedIds: slab(field(layout.removedIds), field(layout.removedCount), 4, 'removedIds'),
    movedIndices: slab(field(layout.movedIndices), field(layout.movedCount), 4, 'movedIndices'),
    dirtyResources: slab(field(layout.dirtyResources), field(layout.dirtyResourceCount), 4, 'dirtyResources'),
    scrollOffsets: slab(field(layout.scrollOffsets), field(layout.scrollCount), SCROLL.size, 'scrollOffsets'),
    sceneEpoch: field(layout.sceneEpoch),
    textSlabEpoch: key(layout.textSlabEpoch),
    paragraphEpoch: key(layout.paragraphEpoch),
    nodeToParagraph: paraCount > 0 || n2pPtr !== 0 ? slab(n2pPtr, cap, 4, 'nodeToParagraph') : EMPTY,
    paragraphs: slab(field(layout.paragraphs), paraCount, NV_PARAGRAPH_SPAN_SIZE, 'paragraphs'),
    paragraphRuns: slab(field(layout.paragraphRuns), field(layout.paragraphRunCount), NV_TEXT_RUN_SIZE, 'paragraphRuns'),
    paragraphText: new Uint8Array(paraText.buffer, paraText.byteOffset, paraText.byteLength),
    overlays: slab(field(layout.overlays), field(layout.overlayCount), NV_OVERLAY_ITEM_SIZE, 'overlays'),
    paramOverrides: slab(field(layout.paramOverrides), field(layout.paramOverrideCount), NV_PARAM_OVERRIDE_SIZE, 'paramOverrides'),
    facts,
    tables,
  };
}

/** `count` records of `size` bytes fit `view` (division: no product to overflow or NaN). */
export function requireRecords(view: DataView, count: number, size: number, what: string): void {
  if (!(isIntIn(count, 0, 0xffff_ffff) && Math.floor(view.byteLength / size) >= count)) {
    throw new SceneError('missingSlab', `${what} holds ${view.byteLength} bytes, need ${count} x ${size}`);
  }
}

/** Whole records of `size` bytes in `view`; a ragged tail is a malformed slab. */
export function recordCount(view: DataView, size: number, what: string): number {
  if (view.byteLength % size !== 0) throw new SceneError('missingSlab', `${what} holds ${view.byteLength} bytes, not a multiple of ${size}`);
  return view.byteLength / size;
}

/** The leading `u32` of each of `count` `size`-byte records is strictly ascending. */
export function ascending(view: DataView, count: number, size: number, what: string): void {
  let previous = -1;
  for (let i = 0; i < count; i++) {
    const v = view.getUint32(i * size, true);
    if (v <= previous) throw new SceneError('missingSlab', `${what} not strictly ascending at ${v}`);
    previous = v;
  }
}

export function u32At(view: DataView, i: number, count: number, what: string): number {
  if (!isIntIn(i, 0, count - 1)) throw new RangeError(`${what} ${i} outside ${count}`);
  return view.getUint32(i * 4, true);
}

export function isBoundaryIn(slab: Uint8Array, at: number): boolean {
  return at === slab.length || (slab[at]! & 0xc0) !== 0x80;
}
