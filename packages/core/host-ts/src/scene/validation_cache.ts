import { Key64 } from '../codec/key64.ts';

const ZERO_EPOCH = new Key64(0, 0);

function isZeroEpoch(k: Key64): boolean {
  return k.lo === 0 && k.hi === 0;
}

function sameView(
  cachedBuf: ArrayBufferLike | null,
  cachedOff: number,
  cachedLen: number,
  view: ArrayBufferView,
): boolean {
  if (cachedLen !== view.byteLength) return false;
  if (view.byteLength === 0) return cachedBuf === null && cachedOff === 0;
  return cachedBuf === view.buffer && cachedOff === view.byteOffset;
}

/**
 * Per-session validation cache for `SceneReader` / `SceneReader.fromLinearMemory`.
 *
 * Skips O(`text_slab_len`) UTF-8 validation and O(`node_capacity + paragraphs`) paragraph slab
 * validation on steady-state frames when `sceneEpoch`, the monotonic non-zero producer epochs
 * (`textSlabEpoch` / `paragraphEpoch`), and every backing `ArrayBuffer` identity, byte offset,
 * and byte length match the previously accepted frame. Any rejected frame resets the cache.
 */
export class SceneValidationCache {
  private _valid = false;
  private sceneEpoch = 0;
  private textSlabEpoch: Key64 = ZERO_EPOCH;
  private textSlabBuf: ArrayBufferLike | null = null;
  private textSlabOff = 0;
  private textSlabLen = 0;
  private paragraphEpoch: Key64 = ZERO_EPOCH;
  private nodeCapacity = 0;
  private n2pBuf: ArrayBufferLike | null = null;
  private n2pOff = 0;
  private n2pLen = 0;
  private paraBuf: ArrayBufferLike | null = null;
  private paraOff = 0;
  private paraLen = 0;
  private runBuf: ArrayBufferLike | null = null;
  private runOff = 0;
  private runLen = 0;
  private paraTextBuf: ArrayBufferLike | null = null;
  private paraTextOff = 0;
  private paraTextLen = 0;
  lastTextSlabCached = false;
  lastParagraphCached = false;

  get valid(): boolean {
    return this._valid;
  }

  reset(): void {
    this._valid = false;
    this.sceneEpoch = 0;
    this.textSlabEpoch = ZERO_EPOCH;
    this.textSlabBuf = null;
    this.textSlabOff = 0;
    this.textSlabLen = 0;
    this.paragraphEpoch = ZERO_EPOCH;
    this.nodeCapacity = 0;
    this.n2pBuf = null;
    this.n2pOff = 0;
    this.n2pLen = 0;
    this.paraBuf = null;
    this.paraOff = 0;
    this.paraLen = 0;
    this.runBuf = null;
    this.runOff = 0;
    this.runLen = 0;
    this.paraTextBuf = null;
    this.paraTextOff = 0;
    this.paraTextLen = 0;
    this.lastTextSlabCached = false;
    this.lastParagraphCached = false;
  }

  matchesTextSlab(sceneEpoch: number, textSlabEpoch: Key64, textSlab: Uint8Array): boolean {
    return (
      this._valid &&
      this.sceneEpoch === sceneEpoch &&
      !isZeroEpoch(textSlabEpoch) &&
      this.textSlabEpoch.equals(textSlabEpoch) &&
      sameView(this.textSlabBuf, this.textSlabOff, this.textSlabLen, textSlab)
    );
  }

  matchesParagraphs(
    textSlabMatched: boolean,
    paragraphEpoch: Key64,
    nodeCapacity: number,
    nodeToParagraph: DataView,
    paragraphs: DataView,
    paragraphRuns: DataView,
    paragraphText: Uint8Array,
  ): boolean {
    return (
      textSlabMatched &&
      !isZeroEpoch(paragraphEpoch) &&
      this.paragraphEpoch.equals(paragraphEpoch) &&
      this.nodeCapacity === nodeCapacity &&
      sameView(this.n2pBuf, this.n2pOff, this.n2pLen, nodeToParagraph) &&
      sameView(this.paraBuf, this.paraOff, this.paraLen, paragraphs) &&
      sameView(this.runBuf, this.runOff, this.runLen, paragraphRuns) &&
      sameView(this.paraTextBuf, this.paraTextOff, this.paraTextLen, paragraphText)
    );
  }

  commit(
    sceneEpoch: number,
    textSlabEpoch: Key64,
    textSlab: Uint8Array,
    paragraphEpoch: Key64,
    nodeCapacity: number,
    nodeToParagraph: DataView,
    paragraphs: DataView,
    paragraphRuns: DataView,
    paragraphText: Uint8Array,
    textSlabCached: boolean,
    paragraphCached: boolean,
  ): void {
    this._valid = true;
    this.sceneEpoch = sceneEpoch;
    this.textSlabEpoch = textSlabEpoch;
    this.textSlabBuf = textSlab.byteLength > 0 ? textSlab.buffer : null;
    this.textSlabOff = textSlab.byteLength > 0 ? textSlab.byteOffset : 0;
    this.textSlabLen = textSlab.byteLength;
    this.paragraphEpoch = paragraphEpoch;
    this.nodeCapacity = nodeCapacity;
    this.n2pBuf = nodeToParagraph.byteLength > 0 ? nodeToParagraph.buffer : null;
    this.n2pOff = nodeToParagraph.byteLength > 0 ? nodeToParagraph.byteOffset : 0;
    this.n2pLen = nodeToParagraph.byteLength;
    this.paraBuf = paragraphs.byteLength > 0 ? paragraphs.buffer : null;
    this.paraOff = paragraphs.byteLength > 0 ? paragraphs.byteOffset : 0;
    this.paraLen = paragraphs.byteLength;
    this.runBuf = paragraphRuns.byteLength > 0 ? paragraphRuns.buffer : null;
    this.runOff = paragraphRuns.byteLength > 0 ? paragraphRuns.byteOffset : 0;
    this.runLen = paragraphRuns.byteLength;
    this.paraTextBuf = paragraphText.byteLength > 0 ? paragraphText.buffer : null;
    this.paraTextOff = paragraphText.byteLength > 0 ? paragraphText.byteOffset : 0;
    this.paraTextLen = paragraphText.byteLength;
    this.lastTextSlabCached = textSlabCached;
    this.lastParagraphCached = paragraphCached;
  }
}
