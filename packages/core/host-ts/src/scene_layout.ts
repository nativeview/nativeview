/** Byte offsets of the wasm32 `NveSceneView` / `NveTableView` fields read by `SceneReader.fromLinearMemory`. */

/** Byte offsets of `NveTableView` fields inside wasm32 linear memory (pointers are u32). */
export interface TableViewLayout {
  readonly stride: number;
  readonly keyLo: number;
  readonly keyHi: number;
  readonly slot: number;
  readonly words: number;
  readonly rowCount: number;
  readonly dirtyCount: number;
  readonly rowIndexDirLen: number;
  readonly rowIndexPageCount: number;
  readonly rows: number;
  readonly owners: number;
  readonly dirtyRows: number;
  readonly rowIndexDir: number;
  readonly rowIndexPages: number;
}

/** Byte offsets of `NveSceneView` fields inside wasm32 linear memory. */
export interface SceneLayout {
  readonly schemaHash: number;
  readonly frameId: number;
  readonly nodeCapacity: number;
  readonly dirtyCount: number;
  readonly removedCount: number;
  readonly textSlabLen: number;
  readonly childrenSlabLen: number;
  readonly tableCount: number;
  readonly scrollCount: number;
  readonly sceneEpoch: number;
  readonly dirtyResourceCount: number;
  readonly movedCount: number;
  readonly paragraphCount: number;
  readonly paragraphRunCount: number;
  readonly paragraphTextLen: number;
  readonly commandCount: number;
  readonly commandBytesLen: number;
  readonly overlayCount: number;
  readonly rows: number;
  readonly rects: number;
  readonly textSlab: number;
  readonly childrenSlab: number;
  readonly dirtyIndices: number;
  readonly removedIds: number;
  readonly tables: number;
  readonly scrollOffsets: number;
  readonly dirtyResources: number;
  readonly movedIndices: number;
  readonly nodeToParagraph: number;
  readonly paragraphs: number;
  readonly paragraphRuns: number;
  readonly paragraphText: number;
  readonly commands: number;
  readonly commandBytes: number;
  readonly overlays: number;
  readonly facts: number;
  readonly factCount: number;
  readonly sceneFact: SceneFactLayout;
  readonly tableView: TableViewLayout;
}

/** `NveSceneFact` byte offsets (wasm32). */
export interface SceneFactLayout {
  readonly size: number;
  readonly factId: number;
  readonly stride: number;
  readonly count: number;
  readonly data: number;
}
