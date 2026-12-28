/**
 * SSR-safe Custom Element base and HTML attribute parsers shared across Light-DOM module elements.
 */

export const BaseHTMLElement: typeof HTMLElement =
  typeof HTMLElement !== 'undefined'
    ? HTMLElement
    : (class {} as unknown as typeof HTMLElement);

/** Parses an optional HTML attribute into a finite number, falling back to `fallback`. */
export function parseNumAttr(value: string | null, fallback: number): number {
  if (value === null || value.trim() === '') return fallback;
  const n = Number(value);
  return Number.isFinite(n) ? n : fallback;
}

/**
 * Parses an optional HTML boolean attribute (`"false"`, `"0"`, `"no"` -> `false`; any other
 * present attribute value -> `true`).
 */
export function parseBoolAttr(value: string | null, defaultValue: boolean): boolean {
  if (value === null) return defaultValue;
  const lower = value.trim().toLowerCase();
  if (lower === 'false' || lower === '0' || lower === 'no') return false;
  return true;
}

/**
 * Shared base Custom Element for session-bound `<video>` hosts (`<nv-camera-preview>`, `<nv-video>`),
 * providing normalized `sessionId` and `fit` accessors.
 */
export abstract class NvMediaSessionElement<TFit extends string> extends BaseHTMLElement {
  protected _sessionId = 0;
  protected _fit: TFit;

  constructor(defaultFit: TFit) {
    super();
    this._fit = defaultFit;
  }

  protected abstract normalizeFit(value: string | null | undefined): TFit;
  protected abstract syncVideoElement(): void;

  get sessionId(): number {
    return this._sessionId;
  }

  set sessionId(value: number) {
    const next = Number.isFinite(value) && value > 0 ? Math.trunc(value) : 0;
    if (this._sessionId === next) return;
    this._sessionId = next;
    this.syncVideoElement();
  }

  get fit(): TFit {
    return this._fit;
  }

  set fit(value: TFit) {
    const next = this.normalizeFit(value);
    if (this._fit === next) return;
    this._fit = next;
    this.syncVideoElement();
  }
}
