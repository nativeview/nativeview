/** Scene fixtures shared by the host-ts scene suites: field specs, row words, and one wasm32 linear-memory frame. */
import assert from 'node:assert/strict';

import {
  FieldKind,
  Key64,
  sceneFactEntries,
  NVE_LAYOUT_RECT_LAYOUT,
  NVE_NODE_ROW_LAYOUT,
  NVE_PRIMARY_SLOT_NONE,
  NVE_ROW_INDEX_NO_PAGE,
  NVE_ROW_INDEX_PAGE_LEN,
  NVE_SCENE_LAYOUT_WASM32,
  NVE_SCENE_VIEW_LAYOUT,
  NVE_SCROLL_OFFSET_LAYOUT,
  SceneError,
  SceneReader,
  field,
} from '../src/index.ts';
import type { SceneErrorKind, SceneLayout, SceneSlabs } from '../src/index.ts';

export const SCHEMA = new Key64(0xc0ff_ee11, 0xf00d_face); // high bit set on purpose
export const VISUAL = Key64.of('nve.visual');
export const OPACITY = field(0, FieldKind.U32, 0, 8);
export const Z = field(0, FieldKind.I32, 8, 12);
export const VISIBLE = field(0, FieldKind.Bool, 20, 1);
export const WIDTH = field(1, FieldKind.Length);
export const COLOR = field(2, FieldKind.Color);
export const LABEL = field(3, FieldKind.Str);
export const SCALE = field(5, FieldKind.F32);

export const ROWS = [200 | (0xffd << 8) | (1 << 20), 0x4248_0001, 0x8040_2010, 0, 3, 0x3fc0_0000, 2047 << 8, 2, 0, 3, 0, 0x8000_0000];
export const TEXT = [0x68, 0xc3, 0xa9, 0xf0, 0x9f, 0x9a, 0x80]; // "hé" + rocket

export function words(w: readonly number[]): DataView {
  const d = new DataView(new ArrayBuffer(w.length * 4));
  w.forEach((v, i) => d.setUint32(i * 4, v >>> 0, true));
  return d;
}

/** wasm32 layout generated from the Rust `NveSceneView` / `NveTableView` `#[nve_abi]` structs. */
export const WASM32 = NVE_SCENE_LAYOUT_WASM32;
export const NODE_ROW_BYTES = NVE_NODE_ROW_LAYOUT.size;
export const LAYOUT_RECT_BYTES = NVE_LAYOUT_RECT_LAYOUT.size;
export const SCROLL_OFFSET_BYTES = NVE_SCROLL_OFFSET_LAYOUT.size;
export const PRIMARY_SLOT_NONE = NVE_PRIMARY_SLOT_NONE;
export const CAP = 4; // slot 0 is the null node
export const MEMORY_BYTES = 8192;
export const NODE_ID = (index: number, generation: number): number => ((generation << 24) | index) >>> 0;
export const DENSE_SLOT = 3;
export const SPARSE_SLOT = 5;
export const NO_PAGE = NVE_ROW_INDEX_NO_PAGE;

export interface NodeRow {
  tableSet?: readonly number[];
  parent?: number;
  childOff?: number;
  childLen?: number;
  generation?: number;
  primarySlot?: number;
  effects?: number;
  flags?: number;
}

/** Writes one real 32-byte `NveNodeRow`. */
export function nodeRow(r: NodeRow): Uint8Array {
  const d = new DataView(new ArrayBuffer(NODE_ROW_BYTES));
  (r.tableSet ?? [0, 0, 0, 0]).forEach((w, i) => d.setUint32(i * 4, w, true));
  d.setUint32(16, r.parent ?? 0, true);
  d.setUint32(20, r.childOff ?? 0, true);
  d.setUint32(24, r.childLen ?? 0, true);
  d.setUint8(28, r.generation ?? 0);
  d.setUint8(29, r.primarySlot ?? PRIMARY_SLOT_NONE);
  d.setUint8(30, r.effects ?? 0);
  d.setUint8(31, r.flags ?? 0);
  return new Uint8Array(d.buffer);
}

export function rect(x: number, y: number, w: number, h: number): Uint8Array {
  const d = new DataView(new ArrayBuffer(LAYOUT_RECT_BYTES));
  [x, y, w, h].forEach((v, i) => d.setFloat32(i * 4, v, true));
  return new Uint8Array(d.buffer);
}

export function concat(parts: readonly Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

export const asBytes = (d: DataView): Uint8Array => new Uint8Array(d.buffer);

export function scrollOffsets(entries: readonly (readonly [number, number, number])[]): Uint8Array {
  const d = new DataView(new ArrayBuffer(entries.length * SCROLL_OFFSET_BYTES));
  entries.forEach(([id, x, y], i) => {
    d.setUint32(i * 12, id, true);
    d.setFloat32(i * 12 + 4, x, true);
    d.setFloat32(i * 12 + 8, y, true);
  });
  return asBytes(d);
}

export interface Frame {
  memory: ArrayBuffer;
  mem: DataView;
  view: number;
  /** Byte address of each slab, by name. */
  at: Record<string, number>;
}

/**
 * One frame in linear memory. Nodes: 1 (gen 1, children [2, 3], tables dense+sparse), 2 (gen 2,
 * dense table), 3 (gen 1, sparse table). Dense table slot 3 has one row per node slot; sparse table
 * slot 5 holds node 3 (row 0) and node 1 (row 1) behind a row index of 2 directory entries / 1 page.
 */
export function linearMemory(tableWords = 6): Frame {
  const memory = new ArrayBuffer(MEMORY_BYTES);
  const mem = new DataView(memory);
  const bytes = new Uint8Array(memory);
  const at: Record<string, number> = {};
  let cursor = 256;
  const place = (name: string, b: ArrayLike<number>): number => {
    at[name] = cursor;
    bytes.set(b, cursor);
    cursor = (cursor + b.length + 7) & ~7;
    return at[name];
  };
  const live = 1;
  const rowsPtr = place(
    'rows',
    concat([
      nodeRow({}),
      nodeRow({ tableSet: [(1 << DENSE_SLOT) | (1 << SPARSE_SLOT), 0, 0, 0], childOff: 0, childLen: 2, generation: 1, primarySlot: DENSE_SLOT, flags: live }),
      nodeRow({ tableSet: [1 << DENSE_SLOT, 0, 0, 0], parent: NODE_ID(1, 1), generation: 2, effects: 3, flags: live }),
      nodeRow({ tableSet: [1 << SPARSE_SLOT, 0, 0, 0], parent: NODE_ID(1, 1), generation: 1, flags: live }),
    ]),
  );
  place('rects', concat([rect(0, 0, 0, 0), rect(1, 2, 300, 400), rect(-5, 0.5, 10, 20), rect(7, 8, 9, 10)]));
  place('text', TEXT);
  place('children', asBytes(words([NODE_ID(2, 2), NODE_ID(3, 1)])));
  place('dirty', asBytes(words([1, 3])));
  place('moved', asBytes(words([2])));
  place('removed', asBytes(words([42])));
  place('scroll', scrollOffsets([[NODE_ID(1, 1), 1.5, -2], [NODE_ID(2, 2), 3, 4]]));
  place('resources', asBytes(words([10, 20])));
  // Scene facts: the entries' bytes, then the `NveSceneFact` table pointing at them.
  const fl = WASM32.sceneFact;
  const entries = sceneFactEntries({ topLayerStates: new Uint8Array(CAP), boxKinds: new Uint8Array(CAP) });
  const factTable = new Uint8Array(entries.length * fl.size);
  const factView = new DataView(factTable.buffer);
  entries.forEach((e, i) => {
    const base = i * fl.size;
    factView.setUint32(base + fl.factId, e.idLo, true);
    factView.setUint32(base + fl.factId + 4, e.idHi, true);
    factView.setUint32(base + fl.stride, e.stride, true);
    factView.setUint32(base + fl.count, e.count, true);
    factView.setUint32(base + fl.data, place(`fact${i}`, e.data), true);
  });
  place('facts', factTable);
  const denseRows = place('denseRows', asBytes(words([0, 0, 0, 0, 0, 0, ...ROWS, 0, 0, 0, 0, 0, 0])));
  place('denseDirty', asBytes(words([NODE_ID(2, 2)])));
  place('denseDetached', asBytes(words([NODE_ID(3, 1)])));
  const sparseRows = place('sparseRows', asBytes(words([1, 2, 3, 4])));
  place('sparseOwners', asBytes(words([NODE_ID(3, 1), NODE_ID(1, 1)])));
  place('dir', asBytes(words([0, NO_PAGE])));
  const page = new Array<number>(NVE_ROW_INDEX_PAGE_LEN).fill(0);
  page[3] = 1; // node 3 -> row 0
  page[1] = 2; // node 1 -> row 1
  place('pages', asBytes(words(page)));
  const tl = WASM32.tableView;
  const tables = place('tables', new Uint8Array(2 * tl.stride));
  const writeTable = (base: number, fields: readonly (readonly [number, number])[]): void => {
    for (const [off, v] of fields) mem.setUint32(base + off, v >>> 0, true);
  };
  writeTable(tables, [
    [tl.keyLo, VISUAL.lo], [tl.keyHi, VISUAL.hi], [tl.slot, DENSE_SLOT], [tl.words, tableWords], [tl.rowCount, CAP],
    [tl.dirtyCount, 1], [tl.detachedCount, 1], [tl.rows, denseRows], [tl.owners, 0], [tl.dirtyOwners, at.denseDirty!],
    [tl.detachedOwners, at.denseDetached!],
  ]);
  writeTable(tables + tl.stride, [
    [tl.keyLo, 1], [tl.keyHi, 2], [tl.slot, SPARSE_SLOT], [tl.words, 2], [tl.rowCount, 2], [tl.rows, sparseRows],
    [tl.owners, at.sparseOwners!], [tl.rowIndexDirLen, 2], [tl.rowIndexPageCount, 1], [tl.rowIndexDir, at.dir!], [tl.rowIndexPages, at.pages!],
  ]);
  const view = place('view', new Uint8Array(NVE_SCENE_VIEW_LAYOUT.size));
  SCHEMA.writeLE(bytes, view + WASM32.schemaHash);
  new Key64(7, 0xffff_0000).writeLE(bytes, view + WASM32.frameId); // above 2^53
  for (const [off, v] of [
    [WASM32.nodeCapacity, CAP], [WASM32.dirtyCount, 2], [WASM32.removedCount, 1], [WASM32.textSlabLen, TEXT.length],
    [WASM32.childrenSlabLen, 2], [WASM32.tableCount, 2], [WASM32.scrollCount, 2], [WASM32.sceneEpoch, 9],
    [WASM32.dirtyResourceCount, 2], [WASM32.movedCount, 1], [WASM32.rows, rowsPtr], [WASM32.rects, at.rects!],
    [WASM32.textSlab, at.text!], [WASM32.childrenSlab, at.children!], [WASM32.dirtyIndices, at.dirty!],
    [WASM32.removedIds, at.removed!], [WASM32.tables, tables], [WASM32.scrollOffsets, at.scroll!],
    [WASM32.dirtyResources, at.resources!], [WASM32.movedIndices, at.moved!],
    [WASM32.facts, at.facts!], [WASM32.factCount, entries.length],
  ] as const) mem.setUint32(view + off, v, true);
  return { memory, mem, view, at };
}

export function open(f: Frame, layout: SceneLayout = WASM32): SceneReader {
  return SceneReader.fromLinearMemory(f.memory, f.view, layout, SCHEMA);
}

export function expectScene(kind: SceneErrorKind, fn: () => unknown, what: string): void {
  assert.throws(fn, (e: unknown) => e instanceof SceneError && e.kind === kind, what);
}

export function slabs(over: Partial<SceneSlabs>): SceneSlabs {
  const factCap = Number.isInteger(over.nodeCapacity) && over.nodeCapacity! >= 0 && over.nodeCapacity! <= 64 ? over.nodeCapacity! : 1;
  const empty = new DataView(new ArrayBuffer(0));
  return {
    expectedSchema: SCHEMA, schemaHash: SCHEMA, frameId: Key64.ZERO, nodeCapacity: 1,
    rows: new DataView(new ArrayBuffer(NODE_ROW_BYTES)), rects: new DataView(new ArrayBuffer(LAYOUT_RECT_BYTES)),
    textSlab: new Uint8Array(0), childrenSlab: empty, dirtyIndices: empty, removedIds: empty,
    // Hostile capacities (NaN, -1, ...) fail before the facts: any small table will do.
    facts: sceneFactEntries({ topLayerStates: new Uint8Array(factCap), boxKinds: new Uint8Array(factCap) }),
    ...over,
  };
}
